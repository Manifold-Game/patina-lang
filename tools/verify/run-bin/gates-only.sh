#!/usr/bin/env bash
# gates-only.sh <ref>: the release gates alone, in patina-verify's checkout, for a ref whose
# only change from a fully verified parent is the gates' own runner (batch I, 2026-11-20:
# 51f3782 = 30347c2 + release-gates.sh). Same environment as patina-verify's gate step.
set -u
ref=${1:?ref}
~/.local/bin/power-check || exit 3
cd ~/Documents/patina-lang || exit 2
git checkout -q -- e2e/manifold/Cargo.lock 2>/dev/null
git checkout -q --detach "$ref" || exit 2
export CARGO_BUILD_JOBS=12 BELLOWS_MAX_MB=381000 MANIFOLD_MUTE=1 MANIFOLD_AUDIO=off
export PATINA_MANIFOLD_ENGINE="$HOME/Documents/manifold/.worktrees/patina-slice"
echo "== head $(git rev-parse --short HEAD) engine $(git -C engine rev-parse --short HEAD) base $(git -C base rev-parse --short HEAD) $(date +%H:%M)"
echo "== diff from the verified parent:"; git diff --stat 30347c2 HEAD; git log --oneline 30347c2..HEAD
cd e2e/manifold && export MANIFOLD_HOME="$(mktemp -d)"
../browser/build-bundle.sh 2>&1 | tail -2; echo "bundle exit=${PIPESTATUS[0]}"
./release-gates.sh; echo "gates exit=$?"
echo DONE
