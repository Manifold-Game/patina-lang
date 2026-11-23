#!/usr/bin/env bash
# bulk-check-split.sh <name> <base>: one combined check of .worktrees/merge-bulk across both machines in
# parallel (2026-11-21: the laptop ran 99% busy over 8 hours while the desktop idled about a third of the
# time; the owner approved using the desktop fully).
#   laptop first:  Bellows gc, a disk check, regen (committed), so both machines check the same commit
#   then in parallel:
#     desktop:  clippy, guards, test mods, affected tests (GPU lane included), wasm32  (bulk-check.sh)
#     laptop:   CI smoke's quick steps and CI browser-parity's executor-parity job, the Linux-only checks
# Prints BULK-CHECK-DONE with each side's result. Logs: ~/patina-logs/<name>/ (laptop) and <name>-desk/.
set -u
name=${1:?name}; base=${2:?base}
W=/home/logan/Documents/manifold/.worktrees/merge-bulk
L=/home/logan/patina-logs/$name
mkdir -p "$L"
export CARGO_BUILD_JOBS=8 MANIFOLD_MUTE=1 MANIFOLD_AUDIO=off

lstep() { local s=$1 est=$2; shift 2
  local label="orch: $name $(git -C $W rev-parse --short HEAD) $s (laptop)"
  lease run laptop --prio 10 --est "$est" --label "$label" -- \
    bash -c '~/.local/bin/power-check || exit 1; cd '"$W"' && "$@"' _ "$@" > "$L/$s.log" 2>&1 &
  local pid=$! id="" i
  for i in 1 2 3 4 5 6 7 8 9 10; do
    id=$(lease status 2>/dev/null | grep -F "$label" | grep -o '#[0-9]*' | head -1 | tr -d '#')
    [ -n "$id" ] && break; sleep 1
  done
  # Only regen jumps the queue (both machines wait on its commit); the laptop half queues normally
  # unless SPLIT_FRONT_ALL=1, so a compiler batch landing tonight is not pushed back by it.
  if [ -n "$id" ] && { [ "$s" = regen ] || [ "${SPLIT_FRONT_ALL:-0}" = 1 ]; }; then lease admin reorder "$id" 0 >/dev/null 2>&1; fi
  wait "$pid"; local rc=$?; echo "exit=$rc" >> "$L/$s.log"; echo "== laptop $s exit=$rc $(date +%H:%M)"; return $rc; }

echo "== bellows gc (before): $(timeout 1500 bellows gc --max-mb 381000 2>&1 | head -1)"
avail=$(df --output=avail -BG / | tail -1 | tr -dc 0-9)
[ "${avail:-0}" -ge 200 ] || { echo "== STOPPED: only ${avail} GiB free on / (needs about 200)"; exit 1; }

lstep regen 10m env MANIFOLD_REGEN_REFERENCE=1 bellows run -- cargo t -p contract-describe --test golden the_checked_in_contract_and_reference_are_current \
  || { echo "== STOPPED at regen"; exit 1; }
if [ -n "$(git -C $W status --porcelain)" ]; then
  git -C $W add -A && git -C $W commit -q -m "regenerate: contract reference ($name, contract-describe)

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>" && echo "== regen committed $(git -C $W rev-parse --short HEAD)"
else echo "== regen: no changes"; fi

# Desktop half, from the committed head (bulk-check.sh runs each step under the desktop lease, fail-fast).
BULK_SKIP_REGEN=1 /home/logan/patina-logs/bin/bulk-check.sh "$name-desk" "$base" > "$L/desktop.out" 2>&1 &
dpid=$!

# Laptop half: the Linux-only CI equivalents.
lrc=0
lstep smoke 10m /home/logan/patina-logs/bin/smoke-quick.sh "$W" || lrc=1
lstep parity 40m /home/logan/patina-logs/bin/browser-parity-quick.sh "$W" || lrc=1

wait "$dpid"; drc=$?
echo "== desktop half exit=$drc (see $L/desktop.out)"
grep -E "^== |Summary|FAIL \[|TIMEOUT" "$L/desktop.out" | head -40
echo "== laptop half exit=$lrc"
echo "== bellows gc: $(timeout 1500 bellows gc --max-mb 381000 2>&1 | head -1)"
echo "BULK-CHECK-DONE laptop=$lrc desktop=$drc"
[ "$lrc" -eq 0 ] && [ "$drc" -eq 0 ]
