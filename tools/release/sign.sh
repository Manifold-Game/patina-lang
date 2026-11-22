#!/usr/bin/env bash
# tools/release/sign.sh: sign a release folder's SHA256SUMS with the release key, then
# check the signature with the public half checked in beside this script.
#
#   tools/release/sign.sh <folder>
#
# The key is an `ssh-keygen -Y` signing key (ed25519) kept off every repository, at
# $PATINA_RELEASE_KEY (default ~/.config/patina-release/release_ed25519). Its public
# half is `release-key.pub` here, and the same line is baked into install.sh and
# install.ps1, which verify SHA256SUMS.sig before they install anything. The signature
# is `<folder>/SHA256SUMS.sig`, in the namespace `patina-release`.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
key="${PATINA_RELEASE_KEY:-$HOME/.config/patina-release/release_ed25519}"
dir="${1:?usage: tools/release/sign.sh <folder>}"
sums="$dir/SHA256SUMS"
[ -f "$sums" ] || { echo "sign.sh: no SHA256SUMS in $dir" >&2; exit 2; }
[ -f "$key" ] || { echo "sign.sh: no release key at $key (PATINA_RELEASE_KEY)" >&2; exit 2; }
# The key must be the one the install scripts trust.
want=$(cut -d' ' -f1,2 "$here/release-key.pub")
have=$(ssh-keygen -y -f "$key" | cut -d' ' -f1,2)
[ "$want" = "$have" ] || { echo "sign.sh: $key is not the key release-key.pub names" >&2; exit 1; }

rm -f "$sums.sig"
ssh-keygen -q -Y sign -f "$key" -n patina-release "$sums"
"$here/verify.sh" "$dir"
