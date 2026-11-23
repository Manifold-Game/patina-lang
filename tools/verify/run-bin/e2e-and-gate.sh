#!/usr/bin/env bash
# e2e-and-gate.sh <ref> <verified-parent> <gate-text>: for a ref whose only change from a fully verified
# parent is e2e test code: fmt, patina-verify's full e2e step (through patina-e2e, test-fast), and the
# release gates in the changed files, in patina-verify's checkout and environment.
set -u
ref=${1:?ref}; parent=${2:?parent}; gate=${3:?gate}
~/.local/bin/power-check || exit 3
cd ~/Documents/patina-lang || exit 2
git checkout -q -- e2e/manifold/Cargo.lock 2>/dev/null
git checkout -q --detach "$ref" || exit 2
export CARGO_BUILD_JOBS=12 BELLOWS_MAX_MB=381000 MANIFOLD_MUTE=1
export PATINA_MANIFOLD_ENGINE="$HOME/Documents/manifold/.worktrees/patina-slice"
echo "== head $(git rev-parse --short HEAD) engine $(git -C engine rev-parse --short HEAD) $(date +%H:%M)"
echo "== diff from the verified $parent:"; git diff --stat "$parent" HEAD
# The e2e workspace's `cargo fmt --all` also walks Enki's vendored crates (a workspace error), so its
# files go through rustfmt directly, as the integrations do.
echo "== fmt"; cargo fmt --all --check && rustfmt --edition 2024 --check e2e/manifold/tests/*.rs e2e/manifold/tests/*/*.rs && echo FMT_OK
cd e2e/manifold && export MANIFOLD_HOME="$(mktemp -d)"
echo "== e2e --profile test-fast $(date +%H:%M)"
~/.local/bin/patina-e2e ~/Documents/patina-lang bellows run -- cargo test -j 12 --profile test-fast --no-fail-fast -- --test-threads=6 2>&1 | grep -E '^test result|FAILED|failed|panicked|^error|could not compile|patina-e2e'
echo "e2e exit=${PIPESTATUS[0]} $(date +%H:%M)"
./release-gates.sh "$gate"; echo "gates exit=$?"
echo DONE
