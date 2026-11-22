#!/usr/bin/env bash
# tools/release/verify.sh: check a release folder's SHA256SUMS.sig against the release
# key (release-key.pub), then every file SHA256SUMS lists against its digest.
#
#   tools/release/verify.sh <folder>
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
dir="${1:?usage: tools/release/verify.sh <folder>}"
signers=$(mktemp "${XDG_RUNTIME_DIR:-$HOME/.cache}/patina-signers.XXXXXX")
trap 'rm -f "$signers"' EXIT
printf 'patina-release namespaces="patina-release" %s\n' "$(cut -d' ' -f1,2 "$here/release-key.pub")" > "$signers"
ssh-keygen -Y verify -f "$signers" -I patina-release -n patina-release \
  -s "$dir/SHA256SUMS.sig" < "$dir/SHA256SUMS" >/dev/null
(cd "$dir" && sha256sum --quiet --strict -c SHA256SUMS)
echo "verify.sh: $dir: SHA256SUMS signed by the release key; $(wc -l < "$dir/SHA256SUMS" | tr -d ' ') files match"
