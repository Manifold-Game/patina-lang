#!/usr/bin/env bash
# The release gates: the suite's load and cost tests, at `release`, each test binary
# pinned to CPUs 0-3 (RELEASE_GATES_CPUS to change them). They gate only at release,
# so the suite `#[ignore]`s them ("release gate: run by e2e/manifold/release-gates.sh")
# and this is their one list: a rung that adds a gate appends it to GATES. Their
# times mean something only with the machine to itself.
#
#   ./release-gates.sh          every gate
#   ./release-gates.sh <text>   the gates whose line in GATES holds <text>
#
# Exits nonzero when a gate fails, or when <text> names none.
set -u
cd "$(dirname "$0")" || exit 2

# rung | cargo test's target | the gate's test, where its file holds other tests |
# `unpinned` for a gate that measures nothing and needs the machine's cores (pages
# rendering on SwiftShader). A test that measures and only prints is here too: it runs
# at release, or not at all.
GATES=(
    "8|--test freeze|the_cost_of_a_call_across_mods"
    "9|--test tower_load|"
    "9|--test towers|what_idle_paused_calls_cost_a_tick"
    "10|--test auction|the_house_under_load_and_its_257th_listing"
    "10|--test auction_load|"
    "11|--test crops_load|"
    "11|--test beltworks_load|"
    "12|--test magpie_load|"
    "13|--test questbook_load|"
    "14|--test rope_load|"
    # Need what e2e/browser/build-bundle.sh builds, and Node.
    "15|--test browser_load|"
    "15|--test browser_grapple||unpinned"
    "15|--test browser_dev||unpinned"
    # Prints what publishing takes (jco's and Chromium's time); gates nothing.
    "15|--test publish_costs|"
    # The strings of the standard library (final list C02): fuel per operation.
    "C02|--test probes_server|the_cost_of_each_string_operation"
    # Needs the `enki` link (Enki's checkout) beside `engine`.
    "16|--test brushes_load|"
)

export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER="taskset -c ${RELEASE_GATES_CPUS:-0-3}"
export MANIFOLD_MUTE="${MANIFOLD_MUTE:-1}"
# The engine the suite builds against, and a Manifold home of the run's own (the
# support refuses the player's real one).
[ -n "${PATINA_MANIFOLD_ENGINE:-}" ] || export PATINA_MANIFOLD_ENGINE="$(readlink -f ../../engine)"
[ -n "${MANIFOLD_HOME:-}" ] || export MANIFOLD_HOME="$(mktemp -d)"

ran=0
failed=()
for gate in "${GATES[@]}"; do
    if [ -n "${1:-}" ] && [[ "$gate" != *"$1"* ]]; then
        continue
    fi
    IFS='|' read -r rung target name pin <<<"$gate"
    exact=()
    [ -n "$name" ] && exact=(--exact)
    unpin=()
    [ "$pin" = unpinned ] && unpin=(env -u CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER)
    echo "== release gate, rung $rung: $target${name:+ $name} $(date +%H:%M)"
    # $target is two words (`--test <file>`) and $name one or none.
    # shellcheck disable=SC2086
    if ! "${unpin[@]}" cargo test --release --no-fail-fast $target $name -- \
        --ignored --nocapture --test-threads 1 "${exact[@]}"; then
        failed+=("rung $rung: $target${name:+ $name}")
    fi
    ran=$((ran + 1))
done

if [ "$ran" -eq 0 ]; then
    echo "release gates: none matches '${1:-}'"
    exit 2
fi
echo "== release gates: $ran run, ${#failed[@]} failed $(date +%H:%M)"
for f in "${failed[@]}"; do
    echo "FAILED: $f"
done
[ "${#failed[@]}" -eq 0 ]
