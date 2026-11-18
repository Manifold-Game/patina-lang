#!/usr/bin/env bash
# What the browser tests run against (e2e/manifold/tests/browser_load.rs and
# browser_grapple.rs, through e2e/browser/load.mjs and grapple.mjs), built from the
# linked engine as its own browser gates build it (assert-delivered-client-code.mjs,
# delivered-client-code.sh):
#
#   - the no-game web bundle (crates/manifold-launcher-web, the engine's e2e/build.sh):
#     the page bakes no game, so a session's mods all arrive delivered;
#   - the harness host, `canary-mp-host` (package canary-server), copied to
#     <dest>/target/patina-browser/canary-mp-host;
#   - the host game's two mods, test-world and canary-station, published by the
#     engine's own cargo-mod to <dest>/target/patina-browser/<id>.mod (the page needs
#     them delivered);
#   - Playwright, installed beside the engine's browser gates.
#
# The linked engine's HEAD is exported (`git archive`) into <dest> and built there,
# so the engine checkout is never written. All of it is kept until the engine's HEAD
# moves (`<dest>/.engine-rev`, written last: a build that failed leaves none).
# Uncommitted engine changes are not in it.
#
#   e2e/browser/build-bundle.sh [<dest>]
#
# <dest> is by default the repository's target/web-engine, which the tests read
# (PATINA_WEB_ENGINE names another). CARGO_TARGET_DIR is the build's (by default
# target/web-engine-target). It needs what the engine's builds need: the nightly
# build.sh names, wasm-pack, the engine's toolchain, Node and npm. It prints the
# tree's path last.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
engine=$(readlink -f "${PATINA_MANIFOLD_ENGINE:-$repo/engine}")
dest=${1:-$repo/target/web-engine}
rev=$(git -C "$engine" rev-parse HEAD)
out="$dest/target/patina-browser"

if [ "$(cat "$dest/.engine-rev" 2>/dev/null || true)" != "$rev" ]; then
    echo "build-bundle: the engine at $rev into $dest" >&2
    rm -rf "$dest"
    mkdir -p "$dest"
    git -C "$engine" archive "$rev" | tar -x -C "$dest"
    (
        cd "$dest"
        export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$repo/target/web-engine-target}"
        MANIFOLD_WEB_GAME_CRATE=crates/manifold-launcher-web \
            bash crates/manifold-host-web/e2e/build.sh
        mkdir -p "$out"
        cargo build -q -p canary-server --bin canary-mp-host
        cp "$CARGO_TARGET_DIR/debug/canary-mp-host" "$out/canary-mp-host"
        for id in test-world canary-station; do
            cargo run -q -p cargo-mod -- publish --manifest "tools/test-mods/$id/mod.toml" \
                --out "$out/$id.mod"
        done
    )
    echo "$rev" >"$dest/.engine-rev"
fi
(
    cd "$dest/crates/manifold-host-web/e2e"
    [ -d node_modules/playwright ] || npm install --no-audit --no-fund --ignore-scripts >&2
)
echo "$dest"
