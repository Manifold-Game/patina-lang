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

# Free memory before a timed gate, so its times are the code's (2026-11-20, batch I).
# On a machine whose memory is full of cache and swapped pages (zram, swappiness 150),
# a gate that allocates finds no free pages: the kernel reclaims and compresses pages
# into zram while the gate runs, on any core, the gates' own included. The cause was
# reproduced: browser_load alone stalled on memory 0.25 ms and passed; right after
# questbook_load and rope_load it stalled 520 ms (500k pages scanned, 430 MB swapped
# out), and the grapple's cold load went from 88 to 106 ms. So before each timed gate,
# after its build: touch enough memory that MemFree reaches the headroom, and let it
# go, so the reclaim happens before the timer starts, not during it.
# RELEASE_GATES_HEADROOM_MB (default 6144; 0 turns it off).
headroom() {
    [ "${RELEASE_GATES_HEADROOM_MB:-6144}" -gt 0 ] && [ -r /proc/meminfo ] || return 0
    python3 -I -c '
import sys
info = {l.split(":")[0]: int(l.split()[1]) for l in open("/proc/meminfo")}
want = int(sys.argv[1]) * 1024
free = info["MemFree"]
# Never more than half of what the kernel can give back, so this never swaps hard itself.
short = min(want - free, info.get("MemAvailable", 0) // 2)
if short > 0:
    b = bytearray(short * 1024)
    for i in range(0, len(b), 4096):
        b[i] = 1
    del b
after = next(int(l.split()[1]) for l in open("/proc/meminfo") if l.startswith("MemFree:"))
print(f"memory: {free // 1024} MB free, {after // 1024} MB after making room for the gate")
' "${RELEASE_GATES_HEADROOM_MB:-6144}"
}
# Milliseconds every task stalled on memory (the kernel's pressure stall total), so a
# gate says what its run lost to the machine.
stalled_ms() {
    if [ -r /proc/pressure/memory ]; then
        awk '/^full/ { split($5, a, "="); print int(a[2] / 1000) }' /proc/pressure/memory
    else
        echo 0
    fi
}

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
    # A timed gate is built first, then given its memory headroom, then run.
    if [ "$pin" != unpinned ]; then
        # shellcheck disable=SC2086
        cargo test --release --no-run $target 2>&1 | grep -E '^error' || true
        headroom
    fi
    before=$(stalled_ms)
    # shellcheck disable=SC2086
    if ! "${unpin[@]}" cargo test --release --no-fail-fast $target $name -- \
        --ignored --nocapture --test-threads 1 "${exact[@]}"; then
        failed+=("rung $rung: $target${name:+ $name} (memory stalled $(($(stalled_ms) - before)) ms)")
    fi
    echo "memory: stalled $(($(stalled_ms) - before)) ms during this gate"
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
