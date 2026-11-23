#!/usr/bin/env bash
# bulk-check.sh <name> <base>: the orchestrator's one combined check of a bulk merge in
# .worktrees/merge-bulk, under one `lease hold desktop --prio 10` (2026-11-19, after the owner asked
# to cut compute). Ordered to fail fast and cheap before the ~20-minute test build:
#   1. regen   contract reference on the desktop, diff brought back as a commit (if any)
#   2. clippy  workspace, check mode (~5-10 min): compile errors in any dependent
#   3. guards  manifold-test-support's suite (layer guards, structural funnel, test suites)
#   4. mods    all test mods
#   5. affected tests from <base> (test-fast), GPU lane included
#   6. wasm    the logic crates' wasm32 checks
# A step that fails stops the run (except affected, whose failures are triaged), so a broken
# merge costs minutes, not the test build. Lanes never run wide themselves (defects-batch brief).
set -u
name=${1:?name}; base=${2:?base}
W=/home/logan/Documents/manifold/.worktrees/merge-bulk
L=/home/logan/patina-logs/$name
mkdir -p $L
DR=~/.local/bin/desktop-run
# The test steps (regen, guards, affected) build in a slot of their own per bulk check, so the lanes
# get what they compile (devx-features, 2026-11-19; .scratch/patina-review-2026-11-11/specs/
# devx-features.md section 6). Bellows stores an incremental compile only when its session started
# empty: in the long-lived patina-bulk slot nearly every crate a merge changed reused a session and
# stayed local (bulk-2's wide run kept 306 of its 328 compiles), so every lane in its own slot
# rebuilt them. A fresh slot has no sessions: every compile is stored, under the incremental
# identities the lanes ask for (not CARGO_INCREMENTAL=0: cargo puts that flag into -C metadata, so
# the lanes would never hit those). Desktop A/B (2026-11-19, cargo t -p manifold-server-state --no-run
# after one server-state edit): after a fresh-slot producer, another fresh slot hit 69 of 70 workspace
# crates (249 s; the one left embeds the target dir); the producer's slot-reusing twin had stored none of
# the edit's 3 units. Nothing is deleted here; pc-run retires slots unused for 3 days
# and evicts idle ones when C: runs low. Fix reruns after a check: use another fresh slot
# (patina-bulk-<name>-fixN), not patina-bulk. clippy and wasm keep the warm patina-bulk slot; mods builds in the test slot (see run()).
TSLOT=${BULK_TEST_SLOT:-patina-bulk-$name}
run() { local step=$1 est=$2; shift 2
  local slot=patina-bulk
  # mods builds in the test slot too: the tests look for their test mods in their own target
  # (bulk-6, 2026-11-20: mods in patina-bulk made the fresh-slot tests restore or build 53 test
  # mods again, three of them at dev for ~5 min each under defects-k's D81 freshness check).
  case $step in regen | guards | mods | affected) slot=$TSLOT ;; esac
  LEASE_EST=$est PC_RUN_LABEL="orch: $name $(git -C $W rev-parse --short HEAD) $step" $DR $W $slot "$@" > $L/$step.log 2>&1
  local rc=$?; echo "exit=$rc" >> $L/$step.log; echo "== $step exit=$rc $(date +%H:%M)"; return $rc; }
stop() { echo "== STOPPED at $1: see $L/$1.log"; grep -E "^error|FAIL \[|panicked" $L/$1.log | head -30; exit 1; }

# BULK_SKIP_REGEN=1: the laptop already regenerated and committed (bulk-check-split.sh, 2026-11-21).
if [ "${BULK_SKIP_REGEN:-0}" != 1 ]; then
run regen 15m "set MANIFOLD_REGEN_REFERENCE=1&& cargo t -p contract-describe --test golden the_checked_in_contract_and_reference_are_current && git status --porcelain && git diff --binary --output=..\\regen.patch && (certutil -f -encode ..\\regen.patch ..\\regen.b64 >nul && echo B64-BEGIN && type ..\\regen.b64 && echo B64-END || echo NO-CHANGES: an empty diff)" || stop regen
sed -n '/B64-BEGIN/,/B64-END/p' $L/regen.log | tr -d '\r' | grep -vE 'B64-|-----' | base64 -d > $L/regen.patch
if [ -s $L/regen.patch ]; then
  git -C $W apply --index $L/regen.patch && git -C $W commit -q -m "regenerate: contract reference ($name, contract-describe)

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>" && echo "== regen committed $(git -C $W rev-parse --short HEAD)"
else echo "== regen: no changes"; fi
else echo "== regen: skipped (done on the laptop)"; fi

run clippy 20m "cargo clippy --workspace --all-targets -- -D warnings" || stop clippy
run guards 10m "cargo t -p manifold-test-support --no-fail-fast" || stop guards
run mods 40m bash 'scripts/build-test-mod-cached.sh tools/test-mods/*/mod.toml' || stop mods
run affected 90m "python scripts/affected-tests.py --base $base -- --no-fail-fast"
run wasm 20m "cargo check --target wasm32-unknown-unknown -p manifold-framescope-ecs -p manifold-physics -p manifold-server-state -p manifold-client-state -p manifold-client-plugin-core -p manifold-host-core -p manifold-replay -p manifold-wasm-host-core -p manifold-texture-atlas -p manifold-sky-pack -p manifold-modloader -p manifold-contract -p manifold-jco-glue -p manifold-text -p manifold-egui-text -p manifold-particles -p manifold-particles-editor -p manifold-anim -p manifold-item -p manifold-gameplay -p manifold-nav -p manifold-ai -p manifold-block-model -p manifold-props -p manifold-input -p manifold-acoustics && cargo check --target wasm32-unknown-unknown --no-default-features -p manifold-saves-types -p manifold-ui-chrome -p manifold-ui-runtime -p manifold-ui-ron-cst -p manifold-ui-editor -p manifold-model -p manifold-model-lab -p manifold-item -p manifold-gameplay -p manifold-ai -p manifold-physics && cargo build --target wasm32-unknown-unknown --no-default-features -p manifold-engine"
for f in affected wasm; do echo "== $f: $(tail -1 $L/$f.log)"; grep -E "Summary|FAIL \[|TIMEOUT|^error" $L/$f.log | sort -u | head -40; done
echo BULK-CHECK-DONE
