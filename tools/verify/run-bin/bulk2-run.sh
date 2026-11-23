#!/usr/bin/env bash
# bulk-2's one combined check, under one `lease hold desktop` (orchestrator, 2026-11-19).
# merge-bulk = slice 42525c6d6d + defects-b (ca1e0dad71) + idle-crowd group 9 (729687c994)
# + lane-8's record_item marker. Steps: regenerate the contract reference on the desktop and
# bring the diff back as a commit; then test mods, affected tests from 42525c6d6d, workspace
# clippy, and the logic crates' wasm32 checks, all at the committed HEAD.
set -u
W=/home/logan/Documents/manifold/.worktrees/merge-bulk
L=/home/logan/patina-logs/bulk2
mkdir -p $L
DR=~/.local/bin/desktop-run
run() { local name=$1 est=$2; shift 2
  LEASE_EST=$est PC_RUN_LABEL="orch: bulk-2 $(git -C $W rev-parse --short HEAD) $name" $DR $W patina-bulk "$@" > $L/$name.log 2>&1
  local rc=$?; echo "exit=$rc" >> $L/$name.log; echo "== $name exit=$rc $(date +%H:%M)"; return $rc; }

run regen 15m "set MANIFOLD_REGEN_REFERENCE=1&& cargo t -p contract-describe --test golden && git status --porcelain && git diff --binary --output=..\\regen.patch && certutil -f -encode ..\\regen.patch ..\\regen.b64 >nul && echo B64-BEGIN && type ..\\regen.b64 && echo B64-END"
if grep -q B64-BEGIN $L/regen.log; then
  sed -n '/B64-BEGIN/,/B64-END/p' $L/regen.log | tr -d '\r' | grep -vE 'B64-|-----' | base64 -d > $L/regen.patch
  if [ -s $L/regen.patch ]; then
    git -C $W apply --index $L/regen.patch && git -C $W commit -q -m "regenerate: contract reference after defects-b (contract-describe)

Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>" && echo "== regen committed $(git -C $W rev-parse --short HEAD)"
  else echo "== regen: no changes"; fi
else echo "== regen FAILED, see $L/regen.log"; exit 1; fi

run mods 40m bash 'scripts/build-test-mod-cached.sh tools/test-mods/*/mod.toml'
run affected 150m "python scripts/affected-tests.py --base 42525c6d6d -- --no-fail-fast"
run clippy 30m "cargo clippy --workspace --all-targets -- -D warnings"
run wasm 20m "cargo check --target wasm32-unknown-unknown -p manifold-framescope-ecs -p manifold-physics -p manifold-server-state -p manifold-client-state -p manifold-client-plugin-core -p manifold-host-core -p manifold-replay -p manifold-wasm-host-core -p manifold-texture-atlas -p manifold-sky-pack -p manifold-modloader -p manifold-contract -p manifold-jco-glue -p manifold-text -p manifold-egui-text -p manifold-particles -p manifold-particles-editor -p manifold-anim -p manifold-item -p manifold-gameplay -p manifold-nav -p manifold-ai -p manifold-block-model -p manifold-props -p manifold-input -p manifold-acoustics && cargo check --target wasm32-unknown-unknown --no-default-features -p manifold-saves-types -p manifold-ui-chrome -p manifold-ui-runtime -p manifold-ui-ron-cst -p manifold-ui-editor -p manifold-model -p manifold-model-lab -p manifold-item -p manifold-gameplay -p manifold-ai -p manifold-physics && cargo build --target wasm32-unknown-unknown --no-default-features -p manifold-engine"
for f in mods affected clippy wasm; do echo "== $f: $(tail -1 $L/$f.log)"; grep -E "Summary|FAIL \[|TIMEOUT|^error" $L/$f.log | head -40; done
echo BULK2-DONE
