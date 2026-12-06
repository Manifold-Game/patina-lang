#!/usr/bin/env bash
# The overflow's browser bundle (e2e/browser/overflow/README.md): build the Patina mod
# patina-overflow with this checkout's compiler, then the engine's test game with it
# baked, in the web tree e2e/browser/build-bundle.sh made (an export of the linked
# engine; the engine checkout is never written). As bench/browser-calls/build-web.sh,
# for one mod.
#
#   e2e/browser/overflow/build-web.sh [--restore] [<engine tree>]
#
# <engine tree> is by default target/web-engine (PATINA_WEB_ENGINE names another). The
# tree's page is then this bundle, not the no-game one the browser tests need:
# `--restore` rebuilds the no-game page in the same tree. CARGO_TARGET_DIR is the
# build's, by default target/web-engine-target, as build-bundle.sh's.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
engine=$(readlink -f "${PATINA_MANIFOLD_ENGINE:-$repo/engine}")
restore=0
if [ "${1:-}" = --restore ]; then
    restore=1
    shift
fi
tree=${1:-${PATINA_WEB_ENGINE:-$repo/target/web-engine}}
[ "$(cat "$tree/.engine-rev" 2>/dev/null)" = "$(git -C "$engine" rev-parse HEAD)" ] || {
    echo "build-web: $tree is not the linked engine's build: run e2e/browser/build-bundle.sh" >&2
    exit 2
}
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target/web-engine-target}"

if [ "$restore" = 1 ]; then
    (cd "$tree" && MANIFOLD_WEB_GAME_CRATE=crates/manifold-launcher-web \
        bash crates/manifold-host-web/e2e/build.sh)
    echo "build-web: $tree serves the no-game page again"
    exit 0
fi

# The mod, built as `patina build` builds it, in a folder of its own.
mods="$repo/target/browser-overflow-mods"
rm -rf "$mods"
mkdir -p "$mods"
(cd "$repo" && env -u CARGO_TARGET_DIR cargo build -q --release -p patina --target-dir "$repo/target")
cp -r "$here/patina-overflow" "$mods/patina-overflow"
"$repo/target/release/patina" build "$mods/patina-overflow" --engine "$engine"

# The game crate beside canary-web in the tree, with canary-web's lock.
crate="$tree/tools/test-games/patina-overflow-web"
rm -rf "$crate"
mkdir -p "$crate"
cp -r "$here/web/Cargo.toml" "$here/web/build.rs" "$here/web/src" "$crate/"
cp "$tree/tools/test-games/canary-web/Cargo.lock" "$crate/Cargo.lock"
(cd "$crate" && cargo metadata --offline --format-version 1 >/dev/null)
(cd "$tree" && PATINA_OVERFLOW_DIR="$mods" MANIFOLD_WEB_GAME_CRATE=tools/test-games/patina-overflow-web \
    bash crates/manifold-host-web/e2e/build.sh)
echo "build-web: $tree serves the overflow (restore with --restore)"
