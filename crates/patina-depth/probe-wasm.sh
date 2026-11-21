#!/usr/bin/env bash
# probe-wasm.sh [--release] [shape…]: depth-probe built for wasm32-wasip1 and run under node,
# the engine (ENGINE, else engine/ beside the workspace) mapped at /engine. The probe is
# linked with the stack it measures on (patina_depth::MEASURE_STACK, 48 MiB); it exits 1 when
# a stage needs more than patina_syntax::STAGE_STACK. Builds in target/wasm-depth, so its
# flags never touch the native build's cache.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
profile=debug; flag=
if [ "${1:-}" = --release ]; then profile=release; flag=--release; shift; fi
cd "$root"
RUSTFLAGS="-C link-arg=-zstack-size=50331648" cargo build -q $flag -p patina-depth \
  --example depth-probe --target wasm32-wasip1 --target-dir target/wasm-depth
ENGINE=${ENGINE:-$(readlink -f "$root/engine")} \
  node --no-warnings "$here/run-wasi.mjs" "target/wasm-depth/wasm32-wasip1/$profile/examples/depth-probe.wasm" "$@"
