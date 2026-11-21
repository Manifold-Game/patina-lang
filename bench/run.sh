#!/usr/bin/env bash
# The speed benchmark (docs/performance.md): the five compute kernels in native Rust,
# the Rust wasm guest, Patina, LuaJIT, Lua 5.4 and CPython, and the gameplay workload
# in Patina and the Rust guest; then the diagnostics: Patina's kernels with one cost
# taken away each, and the Rust kernels as a bare wasm module on the engine's
# wasmtime, plain, metered, and metered with NaNs canonicalised. Builds what it runs (release), runs every row pinned
# to the same cores, writes one JSON line a row to bench/results/<date>-<head>.jsonl
# and prints the tables.
#
#   bench/run.sh            build, then measure every row (3 warm-up runs, 9 measured)
#   bench/run.sh --check    build, then run each row once: are the answers the same?
#
# Environment:
#   BENCH_CPUS   the cores every row is pinned to (default 0-3: this laptop's
#                full-speed Zen 5 cores; a row on a slower core reads up to 1.6x slow)
#   CARGO_MOD    the engine's cargo-mod, at the linked engine's commit (default: the
#                linked engine's target/test-fast/cargo-mod, else cargo-mod on PATH)
#
# The figures mean something only with the machine to itself: nothing else running,
# on AC power. Where ~/.local/bin/power-check exists it runs first, and a throttled
# machine refuses the run. Needs python3, lua5.4 and luajit on PATH, and what the
# e2e workspace needs (e2e/manifold/README.md: the engine linked at engine/). Luau
# (`luau`) and Godot (`godot`, for GDScript) add their rows where installed.
set -u
cd "$(dirname "$0")" || exit 2
bench="$(pwd)"
repo="$(cd .. && pwd)"

if [ -x "$HOME/.local/bin/power-check" ]; then
    "$HOME/.local/bin/power-check" || { echo "bench: refused, the machine is throttled"; exit 3; }
fi

check=0
[ "${1:-}" = --check ] && check=1
cpus="${BENCH_CPUS:-0-3}"
pin=(taskset -c "$cpus")
engine="$(readlink -f "$repo/engine")"
head="$(git -C "$repo" rev-parse --short HEAD)"
engine_head="$(git -C "$engine" rev-parse --short=10 HEAD)"
mkdir -p results
out="$bench/results/$(date +%Y-%m-%d-%H%M)-$head$([ "$check" = 1 ] && echo -check).jsonl"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-12}"

# The engine's packer builds the Rust guest; it must be the linked engine's own.
cargo_mod="${CARGO_MOD:-}"
if [ -z "$cargo_mod" ]; then
    cargo_mod="$engine/target/test-fast/cargo-mod"
    [ -x "$cargo_mod" ] || cargo_mod="$(command -v cargo-mod || true)"
fi
[ -x "$cargo_mod" ] || { echo "bench: no cargo-mod (set CARGO_MOD)"; exit 2; }
if ! "$cargo_mod" --version | grep -q "engine $engine_head"; then
    echo "bench: $cargo_mod is not the linked engine's ($engine_head): $("$cargo_mod" --version)"
    exit 2
fi

echo "== build $(date +%H:%M)"
cargo build -q --release -p patina-bench-native || exit 1
cargo build -q --release --target wasm32-unknown-unknown -p patina-bench-kernels-wasm || exit 1
(cd rust-guest && "$cargo_mod" build --manifest mod.toml >/dev/null) || exit 1
(cd ../e2e/manifold && PATINA_MANIFOLD_ENGINE="$engine" cargo test -q --release --test speed --no-run) || exit 1

{
    printf '{"meta": true, "head": "%s", "engine": "%s", "cpus": "%s", "check": %s, ' \
        "$head" "$engine_head" "$cpus" "$([ "$check" = 1 ] && echo true || echo false)"
    printf '"rustc": "%s", "python": "%s", "lua": "%s", "luajit": "%s", "date": "%s"}\n' \
        "$(rustc -V)" "$(python3 --version)" "$(lua5.4 -v 2>&1 | cut -d' ' -f1-2)" \
        "$(luajit -v | cut -d' ' -f1-2)" "$(date -Iseconds)"
} > "$out"

if [ "$check" = 1 ]; then
    export BENCH_WARM=1 BENCH_RUNS=1
fi
row() {
    echo "== $1 $(date +%H:%M:%S)"
    shift
    # Only the rows' JSON lines (Godot prints a banner too).
    "$@" | grep --line-buffered '^{"lang"' | tee -a "$out" | cut -c1-120
}
row native "${pin[@]}" target/release/patina-bench-native
row cpython "${pin[@]}" python3 -I python/kernels.py
row "lua 5.4" "${pin[@]}" lua5.4 lua/run.lua lua/kernels.lua
row luajit "${pin[@]}" luajit lua/run.lua lua/kernels.lua
# Luau and GDScript where installed (not on the benchmark machine yet: the owner's
# installs, docs/performance.md "Not measured"). Luau runs lua/kernels.lua as it is,
# interpreted and with its native code generator.
warm="${BENCH_WARM:-3}"
runs="${BENCH_RUNS:-9}"
if command -v luau >/dev/null; then
    row luau "${pin[@]}" luau -O2 luau/run.luau -a "$warm" "$runs" luau
    row "luau --codegen" "${pin[@]}" luau -O2 --codegen luau/run.luau -a "$warm" "$runs" luau-codegen
else
    echo "== luau: not installed, its rows left out"
fi
if command -v godot >/dev/null; then
    row gdscript "${pin[@]}" godot --headless --script gdscript/kernels.gd -- "$warm" "$runs"
else
    echo "== gdscript: godot not installed, its rows left out"
fi
echo "== patina and the rust wasm guest in the engine, and the sandbox taken apart $(date +%H:%M:%S)"
home="$(mktemp -d)"
(
    cd ../e2e/manifold &&
        MANIFOLD_HOME="$home" MANIFOLD_MUTE=1 MANIFOLD_AUDIO=off PATINA_MANIFOLD_ENGINE="$engine" \
            CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER="taskset -c $cpus" \
            cargo test -q --release --test speed -- --ignored --nocapture --test-threads 1
) > "$bench/results/.engine.log" 2>&1
status=$?
grep '^{"lang"' "$bench/results/.engine.log" >> "$out"
grep -v '^{"lang"' "$bench/results/.engine.log" | tail -20
rm -rf "$home"
[ "$status" -eq 0 ] || { echo "bench: the engine rows failed (exit $status)"; exit 1; }

echo "== results: $out"
python3 -I table.py "$out"
