#!/usr/bin/env bash
# gate-memory-repro.sh: batch I's gate order (questbook_load, rope_load, browser_load) with the
# kernel's memory-stall and reclaim counters read around browser_load, to test whether memory
# pressure (zram swap, kswapd) caused batch I's 0.8% cold-load miss (2026-11-20).
set -u
~/.local/bin/power-check || exit 3
cd ~/Documents/patina-lang/e2e/manifold || exit 2
export MANIFOLD_MUTE=1 MANIFOLD_AUDIO=off PATINA_MANIFOLD_ENGINE="$HOME/Documents/manifold/.worktrees/patina-slice"
snap() { echo "MEM $1 $(date +%T) psi_full_us=$(awk '/^full/{split($5,a,"=");print a[2]}' /proc/pressure/memory) $(grep -E '^(pgscan_kswapd|pgscan_direct|allocstall_movable|allocstall_normal|pswpin|pswpout|pgmajfault) ' /proc/vmstat | tr '\n' ' ') swap_used_mb=$(free -m | awk '/Swap/{print $3}') avail_mb=$(free -m | awk '/Mem/{print $7}')"; }
for round in ${ROUNDS:-1}; do
  echo "== round $round: browser_load alone first"
  snap before-alone; ./release-gates.sh browser_load 2>&1 | grep -E '^load: patina-frost|over|gates:'; snap after-alone
  echo "== round $round: after questbook_load and rope_load"
  ./release-gates.sh questbook_load 2>&1 | grep -E 'gates:'; ./release-gates.sh rope_load 2>&1 | grep -E 'gates:'
  snap before-after-questbook; ./release-gates.sh browser_load 2>&1 | grep -E '^load: patina-frost|over|gates:'; snap after-after-questbook
done
