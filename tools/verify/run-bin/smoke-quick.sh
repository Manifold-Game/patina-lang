#!/usr/bin/env bash
# The quick steps of CI's "CI smoke (plumbing and format)" job, run locally on a checkout, so a
# bulk or a PR head finds them before CI bills a run (2026-11-21: PR #583's smoke failed on
# test-merge-queue.py's suite-inputs test, which no local check ran). Skips the steps that
# download tools (actionlint, shellcheck) and the wasm-toolchain action.
#
#   smoke-quick.sh <checkout>
set -u
cd "${1:?checkout}" || exit 2
fail=()
run() {
    echo "== $*"
    if ! "$@"; then
        fail+=("$*")
    fi
}
run cargo fmt --check
run scripts/fmt-standalone.sh --check
run python3 scripts/test-deadline.py
run scripts/test-build-test-mod-cache.sh
run scripts/check-assert-inventory.sh
run python3 scripts/test-merge-queue.py
run bash scripts/test-gpu-run.sh
run python3 scripts/test-bellows-store-refresh.py
run python3 scripts/test-affected-tests.py
run python3 scripts/check-ui-widgets.py --self-test
run python3 scripts/check-ui-widgets.py
run python3 scripts/test-engine-content-report.py
run python3 scripts/test-package-launcher.py
run python3 scripts/test-accept-loopback.py
run python3 scripts/test-accept-timeouts.py
run python3 tools/test-games/test_accept_shot_feedback.py
run scripts/check-standalone-locks.sh
run scripts/test-pre-commit-hook.sh
run python3 scripts/check-guest-crates.py
# The layer guards (manifold-test-support's suite): CI's native tests run them, and a slice fix that tripped one
# (the test-mod preflight filter) failed #587's batch #589 after these quick steps passed (2026-11-22).
run cargo test -q -p manifold-test-support --no-fail-fast
echo "SMOKE-DONE: ${#fail[@]} failed"
for f in "${fail[@]}"; do
    echo "FAILED: $f"
done
[ "${#fail[@]}" -eq 0 ]
