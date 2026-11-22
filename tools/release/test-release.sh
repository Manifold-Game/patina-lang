#!/usr/bin/env bash
# tools/release/test-release.sh: the release pipeline end to end on a stand-in release (a
# `bin/patina` that prints its version), with no build and no network: stage-site.sh lays
# it out and signs it, install.sh installs it from the folder (`--from <path>` and
# `--from file://`) and from the archive, and refuses a release whose SHA256SUMS isn't the
# signed one, an archive that doesn't match its digest, and one with no signature;
# publish.sh plans an upload without connecting and refuses --apply without approval.
#
#   tools/release/test-release.sh
#
# It signs with the release key (sign.sh), so it runs where the key is; elsewhere it says
# so and checks nothing. Its files are under target/release-test.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
key="${PATINA_RELEASE_KEY:-$HOME/.config/patina-release/release_ed25519}"
if [ ! -f "$key" ]; then
  echo "test-release.sh: no release key at $key: nothing checked"
  exit 0
fi
t="$root/target/release-test"
rm -rf "$t"
mkdir -p "$t"
v=0.0.0-test.1
passed=0
ok() { passed=$((passed + 1)); echo "ok: $*"; }
fail() { echo "FAILED: $*" >&2; exit 1; }
# `refused <what> <expected message> <command…>`: the command fails, saying the message.
refused() {
  what="$1"; msg="$2"; shift 2
  if out=$("$@" 2>&1); then fail "$what: it succeeded: $out"; fi
  case "$out" in *"$msg"*) ok "$what" ;; *) fail "$what: said $out" ;; esac
}

# A stand-in release for each platform.
for target in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc; do
  r="$t/build/patina-$v-$target"
  mkdir -p "$r/bin"
  printf '#!/bin/sh\necho "patina %s (stand-in)"\n' "$v" > "$r/bin/patina"
  chmod +x "$r/bin/patina"
  echo "$v" > "$r/VERSION"
  (cd "$r" && find . -type f ! -name MANIFEST.sha256 | sed 's|^\./||' | LC_ALL=C sort | xargs sha256sum > MANIFEST.sha256)
done
tar -C "$t/build" -czf "$t/build/patina-$v-x86_64-unknown-linux-gnu.tar.gz" "patina-$v-x86_64-unknown-linux-gnu"
(cd "$t/build" && python3 -c 'import shutil,sys; shutil.make_archive(sys.argv[1], "zip", ".", sys.argv[1])' "patina-$v-x86_64-pc-windows-msvc")

"$here/stage-site.sh" --version "$v" --out "$t/site" \
  "$t/build/patina-$v-x86_64-unknown-linux-gnu.tar.gz" "$t/build/patina-$v-x86_64-pc-windows-msvc.zip" >/dev/null
d="$t/site/patina/$v"
[ "$(cat "$t/site/patina/latest.txt")" = "$v" ] || fail "latest.txt"
for f in install.sh install.ps1 release-key.pub index.html SHA256SUMS SHA256SUMS.sig \
  "patina-$v-x86_64-unknown-linux-gnu.tar.gz" "patina-$v-x86_64-pc-windows-msvc.zip"; do
  [ -f "$d/$f" ] || fail "the staged release has no $f"
done
[ "$(wc -l < "$d/SHA256SUMS")" = 6 ] || fail "SHA256SUMS lists $(wc -l < "$d/SHA256SUMS") files, not 6"
"$here/verify.sh" "$d" >/dev/null
ok "staged and signed: $(ls "$d" | wc -l) files, verify.sh passes"

# The key baked into both install scripts is release-key.pub's.
pub=$(cut -d' ' -f1,2 "$here/release-key.pub")
grep -qF "RELEASE_KEY=\"$pub\"" "$here/install.sh" || fail "install.sh's RELEASE_KEY isn't release-key.pub"
grep -qF "\$ReleaseKey = '$pub'" "$here/install.ps1" || fail "install.ps1's \$ReleaseKey isn't release-key.pub"
ok "install.sh and install.ps1 hold release-key.pub"

out=$("$d/install.sh" --from "$d" --prefix "$t/p1" --no-link)
case "$out" in *"checked SHA256SUMS's signature"*"checked patina-$v-x86_64-unknown-linux-gnu.tar.gz against SHA256SUMS"*"installed patina $v"*) ;; *) fail "--from <path>: $out" ;; esac
[ -x "$t/p1/share/patina/$v/bin/patina" ] || fail "--from <path> installed nothing"
ok "install --from <path>"
if command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1; then
  out=$("$d/install.sh" --from "file://$d/" --prefix "$t/p2")
  case "$out" in *"fetched patina-$v-x86_64-unknown-linux-gnu.tar.gz"*"patina $v (stand-in)"*) ;; *) fail "--from file://: $out" ;; esac
  [ -L "$t/p2/bin/patina" ] || fail "--from file:// linked nothing"
  ok "install --from file://"
  "$d/install.sh" --prefix "$t/p2" --uninstall >/dev/null
  [ ! -e "$t/p2/share/patina" ] && [ ! -e "$t/p2/bin/patina" ] || fail "--uninstall left files"
  ok "uninstall"
fi
"$d/install.sh" --archive "$d/patina-$v-x86_64-unknown-linux-gnu.tar.gz" --prefix "$t/p3" --no-link >/dev/null
ok "install --archive (signed)"

# SHA256SUMS changed after signing: the signature no longer holds.
cp -R "$d" "$t/forged"
printf "%064d  extra\n" 0 >> "$t/forged/SHA256SUMS"
refused "a SHA256SUMS the key didn't sign" "is not signed by the release key" \
  "$d/install.sh" --from "$t/forged" --prefix "$t/p4"
# Signed by another key.
ssh-keygen -q -t ed25519 -N '' -f "$t/other_key"
cp -R "$d" "$t/other"
rm "$t/other/SHA256SUMS.sig"
ssh-keygen -q -Y sign -f "$t/other_key" -n patina-release "$t/other/SHA256SUMS"
refused "SHA256SUMS signed by another key" "is not signed by the release key" \
  "$d/install.sh" --from "$t/other" --prefix "$t/p4"
refused "sign.sh with another key" "is not the key release-key.pub names" \
  env PATINA_RELEASE_KEY="$t/other_key" "$here/sign.sh" "$t/other"
# The archive changed, its signed digest kept.
cp -R "$d" "$t/tampered"
printf x >> "$t/tampered/patina-$v-x86_64-unknown-linux-gnu.tar.gz"
refused "an archive that doesn't match its signed digest" "doesn't match its digest in SHA256SUMS" \
  "$d/install.sh" --archive "$t/tampered/patina-$v-x86_64-unknown-linux-gnu.tar.gz" --prefix "$t/p4"
refused "verify.sh on the tampered archive" "FAILED" "$here/verify.sh" "$t/tampered"
# No signature: refused, unless --unsigned (a local build).
cp -R "$d" "$t/unsigned"
rm "$t/unsigned/SHA256SUMS.sig"
refused "an archive with no signature" "not installing an unsigned release" \
  "$d/install.sh" --archive "$t/unsigned/patina-$v-x86_64-unknown-linux-gnu.tar.gz" --prefix "$t/p4"
"$d/install.sh" --archive "$t/unsigned/patina-$v-x86_64-unknown-linux-gnu.tar.gz" --prefix "$t/p4" --unsigned --no-link >/dev/null
ok "--unsigned installs a local build"
if ls -d "$t"/p*/share/patina/.install.* >/dev/null 2>&1; then fail "an install left its work folder"; fi

# publish.sh: a plan without connecting; --apply refused without the owner's approval.
out=$(DOCS_HOST=no-such-host.invalid "$here/publish.sh" --site "$t/site" --version "$v")
case "$out" in *"Dry run: nothing was sent to no-such-host.invalid"*"/srv/patina-releases/$v/SHA256SUMS.sig"*"/srv/patina-releases/latest.txt"*) ;; *) fail "publish.sh dry run: $out" ;; esac
ok "publish.sh plans the upload"
refused "publish.sh --apply without approval" "needs PATINA_PUBLISH_APPROVED=$v" \
  env -u PATINA_PUBLISH_APPROVED DOCS_HOST=no-such-host.invalid "$here/publish.sh" --site "$t/site" --version "$v" --apply
mkdir -p "$t/forged-site/patina" && cp -R "$t/forged" "$t/forged-site/patina/$v" && echo "$v" > "$t/forged-site/patina/latest.txt"
refused "publish.sh on a forged SHA256SUMS" "Signature verification failed" \
  env DOCS_HOST=no-such-host.invalid "$here/publish.sh" --site "$t/forged-site" --version "$v"

echo "test-release.sh: $passed checks passed"
