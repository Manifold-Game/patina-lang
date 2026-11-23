#!/usr/bin/env bash
# gate-rerun.sh <gate-text> <runs> <log>: re-run one release gate in patina-verify's checkout,
# sampling what else is on the gates' CPUs (0-3) once a second, to find a timing gate's cause.
set -u
gate=$1; runs=$2; log=$3
~/.local/bin/power-check || exit 3
( while :; do echo "SAMPLE $(date +%T) load $(cut -d' ' -f1-3 /proc/loadavg)"; ps -eo pid,psr,pcpu,etimes,comm --sort=-pcpu | awk 'NR>1 && $3>3' | head -8; sleep 1; done ) > $log.samples 2>&1 &
sp=$!
cd ~/Documents/patina-lang/e2e/manifold || exit 2
export MANIFOLD_MUTE=1 MANIFOLD_AUDIO=off PATINA_MANIFOLD_ENGINE="$HOME/Documents/manifold/.worktrees/patina-slice"
for i in $(seq 1 $runs); do echo "== run $i $(date +%T)"; ./release-gates.sh "$gate" 2>&1 | grep -E '^load:|over|^page bundle|gates:'; done
kill $sp
