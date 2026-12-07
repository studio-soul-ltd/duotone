#!/usr/bin/env bash
# Puts our melonDS fork's source at the pinned commit (emulator/melonds.pin) and says what will be
# built. Run by `make emulator-setup` and by the three build scripts first; safe to run again.
#
#   bash emulator/setup_melonds.sh             dev: builds whatever is checked out (edits and
#                                               untracked files included: that is how the emulator
#                                               is worked on); warns when HEAD isn't the pin
#   bash emulator/setup_melonds.sh --release   also refuses (exit 1) unless HEAD is exactly REV and
#                                               nothing is uncommitted or untracked (ignored build
#                                               folders don't count): a player build must be
#                                               reproducible from the pin alone
#
# Our emulator is a public fork of melonDS 1.1 (github.com/studio-soul-ltd/melonDS, branch
# `duotone`), pinned like battler (engine/setup.sh). The source tree is
# $DUOTONE_MELONDS_SRC if set (an agent's own clone), else <repo>/third_party/melonDS.
#
# It NEVER destroys work: no reset --hard, no clean, no checkout -f, no stash. The tree is
# someone's work area, and the old flow (reset + patch apply on every build) is what this replaces.
#   - no clone                 -> full clone of the fork, `upstream` remote added, REV checked out
#   - REV not in the clone     -> the only time the network is used (fetch, unshallow if shallow)
#   - old patch-era tree (detached at BASE, dirty) -> its diff is saved beside the clone as
#       <SRC>.pre-fork-<date>.patch, then HEAD moves to REV with `reset --mixed`; if the files then
#       equal REV the migration is done, else the leftover differences stay on disk as someone's
#       unsaved work (listed here)
#   - clean, detached, at BASE or an ancestor of REV -> REV is checked out
#   - anything else (dirty, on a branch, elsewhere) -> left alone, with one line saying so
# The clone's LOCAL git identity is set to Studio Soul's noreply address: every commit made there
# goes to a public repo and must never carry a personal email.
set -euo pipefail

RELEASE=0
case "${1:-}" in
    --release) RELEASE=1 ;;
    "") ;;
    *) echo "usage: $0 [--release]" >&2; exit 2 ;;
esac
REPO="$(cd "$(dirname "$0")/.." && pwd)"
PIN="$REPO/emulator/melonds.pin"

# Reads KEY from the pin file (ignores comment and blank lines).
pin() {
    local v
    v="$(grep -E "^$1=" "$PIN" | head -n1 | cut -d= -f2-)"
    [ -n "$v" ] || { echo "melonDS: $PIN has no $1" >&2; exit 1; }
    printf '%s' "$v"
}
URL="$(pin URL)"; UPSTREAM="$(pin UPSTREAM)"; BRANCH="$(pin BRANCH)"
BASE="$(pin BASE)"; REV="$(pin REV)"
FRESH=0
SRC="${DUOTONE_MELONDS_SRC:-$REPO/third_party/melonDS}"
RSHORT="${REV:0:9}"

g() { git -C "$SRC" "$@"; }
have() { g cat-file -e "$1^{commit}" 2>/dev/null; }

# 1. no clone yet: a full clone (not shallow: the fork is small and history is wanted)
if [ ! -e "$SRC/.git" ]; then   # -e: a git worktree has a .git file
    mkdir -p "$(dirname "$SRC")"
    git clone -q "$URL" "$SRC"
    FRESH=1
fi

# 2. remotes: origin = the fork (an old clone of upstream is moved over), upstream = melonDS
if [ "$(g remote get-url origin 2>/dev/null || true)" != "$URL" ]; then
    echo "melonDS: pointing $SRC at our fork ($URL)"
    if g remote get-url origin >/dev/null 2>&1; then g remote set-url origin "$URL"; else g remote add origin "$URL"; fi
fi
g remote get-url upstream >/dev/null 2>&1 || g remote add upstream "$UPSTREAM"

# 3. identity
g config user.name "Studio Soul"
g config user.email "364579092+studio-soul-ltd@users.noreply.github.com"

# 4. network only when the pinned commit isn't here yet
if ! have "$REV"; then
    # name the branch explicitly: a clone made with --branch <tag> only tracks that one ref
    if [ "$(g rev-parse --is-shallow-repository)" = true ]; then
        g fetch -q --unshallow origin "$BRANCH"
    else
        g fetch -q origin "$BRANCH"
    fi
    have "$REV" || { echo "melonDS: $REV is not on $URL ($BRANCH)" >&2; exit 1; }
fi

# a fresh clone is on the branch tip: detach at the pin (the tip may have moved on)
[ "$FRESH" = 1 ] && g checkout -q --detach "$REV"

# 5. move the tree to the pin when that destroys nothing (each case in the header)
settle() {
    local head branch dirty stamp backup
    head="$(g rev-parse HEAD 2>/dev/null || true)"
    branch="$(g symbolic-ref -q --short HEAD || true)"
    dirty="$(g status --porcelain | wc -l | tr -d ' ')"
    [ "$head" = "$REV" ] && return 0
    if [ -z "$branch" ] && [ "$head" = "$BASE" ] && [ "$dirty" != 0 ]; then
        # patch-era tree: upstream 1.1 with the old patch applied. Save it first.
        stamp="$(date +%Y%m%d-%H%M%S)"
        backup="$SRC.pre-fork-$stamp.patch"
        g add -N .
        g diff --binary > "$backup"
        g reset -q --mixed "$REV"
        if [ -z "$(g status --porcelain)" ]; then
            echo "melonDS: old patched tree migrated (backup $backup)"
        else
            echo "melonDS: this tree differs from the pin after the move; it is left as it is (unsaved work on top of the fork). Backup of the old state: $backup. Differing files:"
            g status --porcelain
        fi
        return 0
    fi
    if [ -z "$branch" ] && [ "$dirty" = 0 ] \
       && { [ "$head" = "$BASE" ] || g merge-base --is-ancestor "$head" "$REV"; }; then
        g checkout -q --detach "$REV"
    fi
    return 0  # anything else: someone's work, left alone (the status line below says where it is)
}
settle

# 6. one status line; --release refuses anything but a clean tree at the pin
HEAD_SHA="$(g rev-parse HEAD)"
WHERE="$(g symbolic-ref -q --short HEAD || echo detached)@${HEAD_SHA:0:9}"
DIRTY="$(g status --porcelain | wc -l | tr -d ' ')"
if [ "$RELEASE" = 1 ]; then
    if [ "$HEAD_SHA" != "$REV" ] || [ "$DIRTY" != 0 ]; then
        echo "error: a release build needs $SRC at the pinned commit $RSHORT with nothing uncommitted;" >&2
        echo "       it is at $WHERE (+$DIRTY uncommitted or untracked)." >&2
        echo "       Commit and push your melonDS work to the fork, update emulator/melonds.pin, run" >&2
        echo "       make emulator-setup (docs/EMULATOR_UI.md, The fork rule), or discard the changes." >&2
        exit 1
    fi
    echo "melonDS: release build of $WHERE (clean, = pin)"
else
    echo "melonDS: building $SRC at $WHERE (+$DIRTY uncommitted); pin is $RSHORT"
    if [ "$HEAD_SHA" != "$REV" ]; then
        echo "warning: melonDS HEAD ${HEAD_SHA:0:9} is not the pinned $RSHORT (fine for development; a release build refuses)" >&2
    fi
fi
