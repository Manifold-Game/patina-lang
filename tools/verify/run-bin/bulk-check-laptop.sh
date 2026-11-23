#!/usr/bin/env bash
# bulk-check-laptop.sh <name> <base>: bulk-check.sh's fail-fast combined check, on the laptop
# (Linux) when the desktop queue is long (2026-11-19 23:05). Each step takes its own
# `lease run laptop --prio 10`, so short jobs from other sessions slot in between. 8 jobs (the laptop
# has 30 GB and sessions running). No GPU lane (--no-gpu: the laptop's GPU has Xid 32 device-lost
# history); the next desktop bulk check runs it. Workspace feature unification on the test builds,
# as pc-run does on the desktop.
set -u
name=${1:?name}; base=${2:?base}
W=/home/logan/Documents/manifold/.worktrees/merge-bulk
L=/home/logan/patina-logs/$name
mkdir -p $L
export CARGO_BUILD_JOBS=8 MANIFOLD_MUTE=1 MANIFOLD_AUDIO=off
UNIFY=(env __CARGO_TEST_CHANNEL_OVERRIDE_DO_NOT_USE_THIS=nightly CARGO_UNSTABLE_FEATURE_UNIFICATION=true CARGO_RESOLVER_FEATURE_UNIFICATION=workspace)
# A bulk check is the critical path (the slice, its PR and the compiler batches wait on it), so each
# step moves itself to the front of the laptop queue once requested (2026-11-21: steps waited 12-20 min
# behind long session jobs). A job already running finishes first; nothing is preempted.
step() { local s=$1 est=$2; shift 2
  local label="orch: $name $(git -C $W rev-parse --short HEAD) $s (laptop)"
  lease run laptop --prio 10 --est "$est" --label "$label" -- \
    bash -c '~/.local/bin/power-check || exit 1; cd '"$W"' && "$@"' _ "$@" > $L/$s.log 2>&1 &
  local pid=$! id="" i
  for i in 1 2 3 4 5 6 7 8 9 10; do
    id=$(lease status 2>/dev/null | grep -F "$label" | grep -o '#[0-9]*' | head -1 | tr -d '#')
    [ -n "$id" ] && break; sleep 1
  done
  [ -n "$id" ] && lease admin reorder "$id" 0 >/dev/null 2>&1
  wait "$pid"
  local rc=$?; echo "exit=$rc" >> $L/$s.log; echo "== $s exit=$rc $(date +%H:%M)"; return $rc; }
stop() { echo "== STOPPED at $1: see $L/$1.log"; grep -E "^error|FAIL \[|FAILED|panicked" $L/$1.log | head -30; exit 1; }

# Collect the Bellows cache before the check too, not only after (2026-11-21: it doubled to 747 GiB in about
# 12 hours, and bulk-18's affected step ran out of disk).
echo "== bellows gc (before): $(timeout 1500 bellows gc --max-mb 381000 2>&1 | head -1)"
avail=$(df --output=avail -BG / | tail -1 | tr -dc 0-9)
[ "${avail:-0}" -ge 200 ] || { echo "== STOPPED: only ${avail} GiB free on / (a bulk check needs about 200); free space first"; exit 1; }
step regen 10m env MANIFOLD_REGEN_REFERENCE=1 bellows run -- cargo t -p contract-describe --test golden the_checked_in_contract_and_reference_are_current || stop regen
if [ -n "$(git -C $W status --porcelain)" ]; then
  git -C $W add -A crates docs && git -C $W commit -q -m "regenerate: contract reference ($name, contract-describe)

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>" && echo "== regen committed $(git -C $W rev-parse --short HEAD)"
else echo "== regen: no changes"; fi
# CI smoke's quick steps (fmt checks, test-merge-queue's suite inputs, the standalone locks...), which no
# other step runs (2026-11-21: PR #583's smoke failed on a suite input).
step smoke 10m /home/logan/patina-logs/bin/smoke-quick.sh "$W" || stop smoke
step clippy 25m bellows run -- cargo clippy --workspace --all-targets -- -D warnings || stop clippy
step guards 15m "${UNIFY[@]}" bellows run -- cargo t -p manifold-test-support --no-fail-fast || stop guards
step mods 30m bash -c 'scripts/build-test-mod-cached.sh tools/test-mods/*/mod.toml' || stop mods
# CI browser-parity's executor-parity job (jco names, cargo-mod publish, the parity gate in Chromium,
# tsc), which no other step runs (2026-11-21: batch #584 failed on check-jco-names.sh).
step parity 30m /home/logan/patina-logs/bin/browser-parity-quick.sh "$W" || stop parity
step affected 90m "${UNIFY[@]}" bellows run -- python3 scripts/affected-tests.py --base "$base" --no-gpu -- --no-fail-fast --test-threads 8
step wasm 20m bash -c 'cargo check --target wasm32-unknown-unknown -p manifold-framescope-ecs -p manifold-physics -p manifold-server-state -p manifold-client-state -p manifold-client-plugin-core -p manifold-host-core -p manifold-replay -p manifold-wasm-host-core -p manifold-texture-atlas -p manifold-sky-pack -p manifold-modloader -p manifold-contract -p manifold-jco-glue -p manifold-text -p manifold-egui-text -p manifold-particles -p manifold-particles-editor -p manifold-anim -p manifold-item -p manifold-gameplay -p manifold-nav -p manifold-ai -p manifold-block-model -p manifold-props -p manifold-input -p manifold-acoustics && cargo check --target wasm32-unknown-unknown --no-default-features -p manifold-saves-types -p manifold-ui-chrome -p manifold-ui-runtime -p manifold-ui-ron-cst -p manifold-ui-editor -p manifold-model -p manifold-model-lab -p manifold-item -p manifold-gameplay -p manifold-ai -p manifold-physics && cargo build --target wasm32-unknown-unknown --no-default-features -p manifold-engine'
for f in affected wasm; do echo "== $f: $(tail -1 $L/$f.log)"; grep -E "Summary|FAIL \[|TIMEOUT|^error" $L/$f.log | sort -u | head -40; done
# The Bellows server never collects on its own: on 2026-11-21 its cache had grown to 1,502 GiB against the owner's
# 400 GB budget and the disk reached 99%. Every combined check now ends by collecting it to budget (least recently
# used first; today's builds stay cached).
echo "== bellows gc: $(timeout 1500 bellows gc --max-mb 381000 2>&1 | head -1)"
echo BULK-CHECK-DONE
