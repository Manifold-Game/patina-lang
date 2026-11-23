#!/usr/bin/env bash
# CI's browser-parity "Executor parity (jco WebBackend <-> wasmtime)" job, run locally on a checkout, in
# the job's order, so a slice head finds its failures before a merge-queue batch bills them (2026-11-21:
# batch #584 failed on check-jco-names.sh, which no local check ran). The parity harness's npm deps
# install from the npm cache only (--offline): no download. Keeps going after a failure, as CI's later
# steps did not.
#
#   browser-parity-quick.sh <checkout>
set -u
cd "${1:?checkout}" || exit 2
export MANIFOLD_MUTE=1 MANIFOLD_AUDIO=off

# 1. Never share the GPU with CI (2026-11-21, batch #588): the laptop's self-hosted runner runs CI's GPU render
#    gates outside the lease queue, and this script's Chromium overlapping one timed out its readback. Wait,
#    event-driven on the lease log, while `lease status` shows a CI job here (re-checked after each stop; cap 45 min).
LEASE_LOG="${XDG_STATE_HOME:-$HOME/.local/state}/bellows-lease/log.jsonl"
if command -v lease >/dev/null && [ -f "$LEASE_LOG" ]; then
    waited=0
    while lease status 2>/dev/null | grep -q '^laptop.*CI:' && [ "$waited" -lt 2700 ]; do
        echo "== waiting for CI on this machine: $(lease status 2>/dev/null | grep -o 'CI: .*' | head -1)"
        t0=$(date +%s)
        timeout $((2700 - waited)) bash -c 'tail -n0 -F "$1" 2>/dev/null | grep --line-buffered -m1 "\"ci_stop\"" >/dev/null' _ "$LEASE_LOG"
        waited=$((waited + $(date +%s) - t0))
    done
    [ "$waited" -gt 0 ] && echo "== waited ${waited}s for CI"
fi
# 2. Fidelity with CI's fresh checkout (2026-11-21, batch #588): a test read a test-mod component CI never builds,
#    and passed here because the bulk check builds every test mod first. Move the untracked built components aside
#    for the run (the job's own steps rebuild what CI builds), and put them back on exit.
aside="$HOME/.cache/patina-scratch/parity-aside-$$"
mkdir -p "$aside"
git ls-files --others --exclude-standard --ignored -- 'tools/test-mods/*/*.component.wasm' 'tools/test-mods/*/*.mod' 2>/dev/null |
    while IFS= read -r f; do mkdir -p "$aside/$(dirname "$f")" && mv "$f" "$aside/$f"; done
restore() { (cd "$aside" && find . -type f) | while IFS= read -r f; do f=${f#./}; [ -e "$f" ] || { mkdir -p "$(dirname "$f")"; mv "$aside/$f" "$f"; }; done; rm -rf "$aside"; }
trap restore EXIT
echo "== moved $(find "$aside" -type f | wc -l) prebuilt test-mod files aside (CI's checkout has only what its job restores)"
# Then do what CI's job does first: restore or build exactly the test mods its "Restore or build parity test-mod
# components" step names (read from this checkout's own workflow, so the list stays in step with CI).
ci_mods=$(awk '/Executor parity/{p=1} p&&/setup-test-mod-cache/{q=1} q&&/manifests:/{r=1;next} r&&/mod\.toml/{print $1} r&&!/mod\.toml/&&NF{exit}' .github/workflows/browser-parity.yml)
echo "== CI's parity test mods: $(echo $ci_mods | wc -w)"
fail=()
run() {
    echo "== $* $(date +%H:%M:%S)"
    if ! "$@"; then
        fail+=("$*")
    fi
}
[ -n "$ci_mods" ] && run scripts/build-test-mod-cached.sh $ci_mods
run cargo run -q -p cargo-mod -- build --manifest tools/test-mods/delivery-probe/mod.toml
run bash scripts/check-jco-names.sh
# Twice: CI runs it under plain `cargo test` (tests share a process), and a race between its tests
# passed one local run and failed batch #585 (2026-11-21).
run env MANIFOLD_RUN_JCO_TESTS=1 cargo test -p cargo-mod --test publish_e2e -- --nocapture
run env MANIFOLD_RUN_JCO_TESTS=1 cargo test -p cargo-mod --test publish_e2e -- --nocapture
run cargo run -q -p cargo-mod -- publish --manifest tools/test-mods/canary-station/mod.toml
run cargo run -q -p cargo-mod -- publish --manifest tools/test-mods/stand-in-probe/mod.toml
h=crates/manifold-wasm-host-web/parity-harness
run bash -c "cd $h && npm install --offline --no-audit --no-fund"
run cargo test -p canary --test web_parity -- --ignored --nocapture
run bash -c "cd $h && npx tsc --noEmit -p tsconfig.json"
echo "PARITY-DONE: ${#fail[@]} failed"
for f in "${fail[@]}"; do
    echo "FAILED: $f"
done
[ "${#fail[@]}" -eq 0 ]
