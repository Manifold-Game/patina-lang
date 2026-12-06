#!/usr/bin/env bash
# build.sh [--release] [--engine <checkout or SDK>]: the compiler's wasm build
# (crates/patina-web) for wasm32-unknown-unknown, linked with the compiler's 16 MiB stack
# (its build.rs), in target/wasm-web; then a mod built with it in node
# (tools/web/compile.mjs), to show it runs. The engine is ENGINE, else engine/ beside the
# workspace. The module is target/wasm-web/wasm32-unknown-unknown/<profile>/patina_web.wasm.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
profile=debug; flag=
engine=${ENGINE:-$root/engine}
while [ $# -gt 0 ]; do
  case "$1" in
    --release) profile=release; flag=--release ;;
    --engine) engine=$2; shift ;;
    *) echo "usage: build.sh [--release] [--engine <dir>]" >&2; exit 2 ;;
  esac
  shift
done
cd "$root"
cargo build -q $flag -p patina-web --lib --target wasm32-unknown-unknown --target-dir target/wasm-web
module="target/wasm-web/wasm32-unknown-unknown/$profile/patina_web.wasm"
echo "built $module ($(wc -c < "$module") bytes)"
probe=$(mktemp -d)
trap 'rm -rf "$probe"' EXIT
mkdir -p "$probe/scripts"
printf '[package]\nid = "web-probe"\nversion = "0.1.0"\n\n[runtime]\nmemory = "scratch"\n' > "$probe/mod.toml"
cat > "$probe/scripts/main.pta" <<'PTA'
pub component Counter {
    sync var clicks = 0

    on use(by: Player) {
        clicks += 1
        by.tell("Clicked {clicks} times.")
    }
}
PTA
node --no-warnings "$here/compile.mjs" "$module" --engine "$engine" --mod "$probe" --out "$probe/web_probe.component.wasm"
echo "a mod built in node: $(wc -c < "$probe/web_probe.component.wasm") bytes of component"
