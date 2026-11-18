#!/usr/bin/env bash
# The engine's own test game's web bundle (canary-web), for the browser tests
# (e2e/manifold/tests/browser_load.rs, through e2e/browser/load.mjs).
#
# The linked engine's HEAD is exported (`git archive`) into <dest> and the bundle is
# built there with the engine's own e2e/build.sh, so the engine checkout is never
# written; Playwright is installed beside the engine's browser gates. The export and
# its build are kept until the engine's HEAD moves (`<dest>/.engine-rev`, written
# last, so a build that failed leaves none). Uncommitted engine changes are not in it.
#
#   e2e/browser/build-bundle.sh [<dest>]
#
# <dest> is by default the repository's target/web-engine; `browser_load.rs` reads
# PATINA_WEB_ENGINE, by default the same. CARGO_TARGET_DIR is the build's (by default
# target/web-engine-target). It needs what the engine's build.sh needs: the nightly
# it names, wasm-pack, Node and npm. It prints the tree's path last.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
engine=$(readlink -f "${PATINA_MANIFOLD_ENGINE:-$repo/engine}")
dest=${1:-$repo/target/web-engine}
rev=$(git -C "$engine" rev-parse HEAD)

if [ "$(cat "$dest/.engine-rev" 2>/dev/null || true)" != "$rev" ] \
    || [ ! -f "$dest/crates/manifold-host-web/web/bundle-modules.json" ]; then
    echo "build-bundle: the engine at $rev into $dest" >&2
    rm -rf "$dest"
    mkdir -p "$dest"
    git -C "$engine" archive "$rev" | tar -x -C "$dest"
    (
        cd "$dest"
        export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target/web-engine-target}"
        MANIFOLD_WEB_GAME_CRATE=tools/test-games/canary-web \
            bash crates/manifold-host-web/e2e/build.sh
    )
    echo "$rev" >"$dest/.engine-rev"
fi
(
    cd "$dest/crates/manifold-host-web/e2e"
    [ -d node_modules/playwright ] || npm install --no-audit --no-fund --ignore-scripts >&2
)
echo "$dest"
