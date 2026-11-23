#!/usr/bin/env bash
# gates-audio-ab.sh: brushes_load and rope_load with MANIFOLD_AUDIO unset (as patina-verify runs
# them) against MANIFOLD_AUDIO=off (as gates-only.sh ran them), interleaved, at 2c8ceb0. Tests
# whether the setting explains the preview's 59 us (verify) against 88-92 us (gates-only).
set -u
~/.local/bin/power-check || exit 3
cd ~/Documents/patina-lang/e2e/manifold || exit 2
export CARGO_BUILD_JOBS=12 BELLOWS_MAX_MB=381000 MANIFOLD_MUTE=1
export PATINA_MANIFOLD_ENGINE="$HOME/Documents/manifold/.worktrees/patina-slice"
export MANIFOLD_HOME="$(mktemp -d)"
for round in 1 2; do
  for mode in unset off; do
    echo "== round $round, MANIFOLD_AUDIO=$mode $(date +%T)"
    if [ $mode = off ]; then a=(env MANIFOLD_AUDIO=off); else a=(env -u MANIFOLD_AUDIO); fi
    "${a[@]}" ./release-gates.sh brushes_load 2>&1 | grep -E '^preview \(strata|^gate: [123] lanes|^machine:'
    "${a[@]}" ./release-gates.sh rope_load 2>&1 | grep -E '^\| (10|100) \||^machine:'
  done
done
