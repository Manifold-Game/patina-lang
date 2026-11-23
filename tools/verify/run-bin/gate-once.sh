#!/usr/bin/env bash
# gate-once.sh <ref> <gate-text>: one release gate rerun in patina-verify's checkout (the owner's overnight policy:
# a miss the sampler blames on the machine is rerun once), with the kernel's compaction counters around it.
set -u
ref=$1; gate=$2
~/.local/bin/power-check || exit 3
cd ~/Documents/patina-lang || exit 2
[ "$(git rev-parse --short HEAD)" = "$ref" ] || git checkout -q --detach "$ref" || exit 2
cd e2e/manifold
export MANIFOLD_MUTE=1 MANIFOLD_AUDIO=off PATINA_MANIFOLD_ENGINE="$HOME/Documents/manifold/.worktrees/patina-slice" MANIFOLD_HOME="$(mktemp -d)"
vm() { grep -E '^(compact_stall|compact_fail|compact_success|thp_fault_alloc|thp_fault_fallback|pgmajfault) ' /proc/vmstat | tr '\n' ' '; }
echo "== before: $(vm)"
./release-gates.sh "$gate" 2>&1 | grep -E '^load:|^machine:|over |gates:'
echo "== after: $(vm)"
