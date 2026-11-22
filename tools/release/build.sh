#!/usr/bin/env bash
# tools/release/build.sh: the creator toolchain's archive for this machine's platform
# (Linux; macOS once there is a Mac), built locally. Nothing is uploaded or published:
# releasing is the owner's call (creator-toolchain spec, Q2).
#
#   tools/release/build.sh [--engine <checkout>] [--out <dir>] [--version <v>]
#
# It builds `patina` (profile `dist`) from this checkout and the engine's packer,
# `cargo-mod` (the engine's `release` profile), from the engine checkout (default: the
# `engine` link). It copies the host bundle of the engine's SDK into `sdk/<track>/` (the
# three paths `patina` reads from a checkout) with `SDK.toml`, adds `install.sh`, the README,
# `VERSION` and `MANIFEST.sha256` (every file's digest, which the install checks), packs
# `patina-<version>-<target>.tar.gz` into <out> (default `target/release-archives`) and
# writes its digest into `<out>/SHA256SUMS`.
#
# The engine builds in its own target folder (ENGINE_TARGET_DIR, default
# `<engine>/target`): one target folder per tree.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
engine="$root/engine"
out="$root/target/release-archives"
version="${PATINA_RELEASE_VERSION:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --engine) engine="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    --version) version="$2"; shift 2 ;;
    *) echo "usage: tools/release/build.sh [--engine <checkout>] [--out <dir>] [--version <v>]" >&2; exit 2 ;;
  esac
done
engine=$(readlink -f "$engine")
[ -f "$engine/crates/manifold-wasm-abi/wit/host.json" ] || { echo "build.sh: no engine checkout at $engine" >&2; exit 2; }

# The commits: given (PATINA_BUILD_COMMIT, PATINA_ENGINE_COMMIT), else asked of git.
commit="${PATINA_BUILD_COMMIT:-}"
if [ -z "$commit" ]; then
  commit=$(git -C "$root" rev-parse --short=10 HEAD)
  [ -n "$(git -C "$root" status --porcelain --untracked-files=no)" ] && commit="$commit-dirty"
fi
engine_commit="${PATINA_ENGINE_COMMIT:-}"
if [ -z "$engine_commit" ]; then
  engine_commit=$(git -C "$engine" rev-parse --short=10 HEAD)
  [ -n "$(git -C "$engine" status --porcelain --untracked-files=no)" ] && engine_commit="$engine_commit-dirty"
fi
[ -n "$version" ] || version="0.0.0-local.${commit%-dirty}"
target=$(rustc -vV | sed -n 's/^host: //p')
contract=$(tr -d '[:space:]' < "$engine/crates/manifold-wasm-abi/wit/CONTRACT_VERSION")
track=$(echo "$contract" | cut -d. -f1,2)
name="patina-$version-$target"
echo "build.sh: $name (SDK $track, contract $contract, engine $engine_commit)"

# patina.
patina_target="${CARGO_TARGET_DIR:-$root/target}"
(cd "$root" && PATINA_RELEASE_VERSION="$version" PATINA_BUILD_COMMIT="$commit" \
  cargo build --locked --profile dist -p patina)
# The engine's packer, in the engine's own toolchain and target folder.
engine_target="${ENGINE_TARGET_DIR:-$engine/target}"
(cd "$engine" && CARGO_TARGET_DIR="$engine_target" cargo build --locked --release -p cargo-mod)

stage="$out/stage/$name"
rm -rf "$stage"
mkdir -p "$stage/bin" "$stage/sdk/$track/crates/manifold-contract" "$stage/sdk/$track/docs"
cp "$patina_target/dist/patina" "$stage/bin/patina"
cp "$engine_target/release/cargo-mod" "$stage/bin/cargo-mod"
# The host bundle, in an engine checkout's layout.
mkdir -p "$stage/sdk/$track/crates/manifold-wasm-abi"
cp -R "$engine/crates/manifold-wasm-abi/wit" "$stage/sdk/$track/crates/manifold-wasm-abi/wit"
cp "$engine/crates/manifold-contract/signatures.txt" "$stage/sdk/$track/crates/manifold-contract/"
mkdir -p "$stage/sdk/$track/docs/engine-content"
cp "$engine"/docs/engine-content/*.ron "$stage/sdk/$track/docs/engine-content/"
cat > "$stage/sdk/$track/SDK.toml" <<TOML
# The host bundle of SDK $track, copied by tools/release/build.sh from an engine checkout.
track = "$track"
contract = "$contract"
engine = "$engine_commit"
TOML
cp "$here/install.sh" "$stage/install.sh"
chmod +x "$stage/install.sh" "$stage/bin/patina" "$stage/bin/cargo-mod"
sed -e "s/@VERSION@/$version/g" -e "s/@TARGET@/$target/g" -e "s/@TRACK@/$track/g" \
  -e "s/@ENGINE@/$engine_commit/g" -e "s/@COMMIT@/$commit/g" "$here/README.txt" > "$stage/README.txt"
echo "$version" > "$stage/VERSION"

# What the archive holds, checked: the packer packs for the SDK the bundle is.
"$stage/bin/patina" --version
packs=$("$stage/bin/cargo-mod" mod --version)
echo "$packs"
case "$packs" in
  *"(SDK $track,"*|*"(SDK $track)"*) ;;
  *) echo "build.sh: the packer ($packs) doesn't pack for SDK $track" >&2; exit 1 ;;
esac

(cd "$stage" && find . -type f ! -name MANIFEST.sha256 | sed 's|^\./||' | LC_ALL=C sort \
  | xargs sha256sum > MANIFEST.sha256)
archive="$name.tar.gz"
tar -C "$out/stage" -czf "$out/$archive" "$name"
(cd "$out" && sha256sum "$archive" > "$archive.sha256" && cat ./*.sha256 | LC_ALL=C sort -k2 > SHA256SUMS)
echo "build.sh: $out/$archive ($(du -h "$out/$archive" | cut -f1))"
