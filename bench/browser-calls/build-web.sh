#!/usr/bin/env bash
# The call bench's browser bundle (bench/browser-calls/README.md): build the bench's
# Patina mods with this checkout's compiler, then the engine's test game with them
# baked, in the web tree e2e/browser/build-bundle.sh made (an export of the linked
# engine; the engine checkout is never written).
#
#   bench/browser-calls/build-web.sh [<engine tree>]
#
# <engine tree> is by default target/web-engine (PATINA_WEB_ENGINE names another). The
# tree's page is then this bundle, not the no-game one the browser tests need: run
# `bench/browser-calls/build-web.sh --restore` after, which rebuilds the no-game page
# in the same tree (both builds are incremental in the same target directory).
# CARGO_TARGET_DIR is the build's, by default target/web-engine-target, as
# build-bundle.sh's: one per tree (two trees in one target directory clash, since the
# web crates' libraries are written without a hash in their names). Needs what
# build-bundle.sh needs.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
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

# The mods, built as `patina build` builds them, in a folder of their own.
mods="$repo/target/browser-calls-mods"
rm -rf "$mods"
mkdir -p "$mods"
# The compiler is this checkout's, in its own target directory, not the web build's.
(cd "$repo" && env -u CARGO_TARGET_DIR cargo build -q --release -p patina --target-dir "$repo/target")
patina="$repo/target/release/patina"
for m in patina-callee patina-calls-store patina-calls-answer patina-calls-none \
    patina-calls-trait-store patina-calls-trait-answer patina-calls-trait-none; do
    cp -r "$here/$m" "$mods/$m"
    with=()
    [ "$m" != patina-callee ] && with=(--with "$mods/patina-callee")
    "$patina" build "$mods/$m" --engine "$engine" "${with[@]}"
done

# The game crate beside canary-web in the tree, with canary-web's lock (the engine's
# own, for this commit), settled offline for the crate's name and its one more
# build dependency.
crate="$tree/tools/test-games/patina-calls-web"
rm -rf "$crate"
mkdir -p "$crate"
cp -r "$here/web/Cargo.toml" "$here/web/build.rs" "$here/web/src" "$crate/"
cp "$tree/tools/test-games/canary-web/Cargo.lock" "$crate/Cargo.lock"
(cd "$crate" && cargo metadata --offline --format-version 1 >/dev/null)
(cd "$tree" && PATINA_CALLS_DIR="$mods" MANIFOLD_WEB_GAME_CRATE=tools/test-games/patina-calls-web \
    bash crates/manifold-host-web/e2e/build.sh)
echo "build-web: $tree serves the call bench (restore with --restore)"
