#!/usr/bin/env bash
# gates-script-ab.sh: brushes_load through release-gates.sh as at 30347c2 (what every verify ran:
# preview 58-63 us) against as at 2c8ceb0 (every run since 19:00: 86-93 us), alternating, now.
set -u
~/.local/bin/power-check || exit 3
M=~/Documents/patina-lang/e2e/manifold
cd $M || exit 2
git -C ~/Documents/patina-lang show 30347c2:e2e/manifold/release-gates.sh > $M/.release-gates-30347c2.sh
export CARGO_BUILD_JOBS=12 BELLOWS_MAX_MB=381000 MANIFOLD_MUTE=1
export PATINA_MANIFOLD_ENGINE="$HOME/Documents/manifold/.worktrees/patina-slice"
export MANIFOLD_HOME="$(mktemp -d)"
for round in 1 2; do
  for s in .release-gates-30347c2.sh release-gates.sh; do
    echo "== round $round, $s $(date +%T)"
    bash ./$s brushes_load 2>&1 | grep -E '^preview \(strata|^machine:'
  done
done
rm -f $M/.release-gates-30347c2.sh
