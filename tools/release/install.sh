#!/bin/sh
# install.sh: install the Patina creator toolchain (Linux; macOS once a release is built
# for it) from a release.
#
#   ./install.sh --from <version folder URL or path>   a hosted release (docs.manifold.quest/patina/<version>/)
#   ./install.sh --archive <patina-….tar.gz>           an archive with SHA256SUMS and SHA256SUMS.sig beside it
#   ./install.sh                                        inside an unpacked release
#   options: [--prefix <dir>] [--no-link] [--unsigned] [--uninstall]
#
# - A release is signed: SHA256SUMS.sig is an `ssh-keygen -Y` signature of SHA256SUMS by the
#   release key, whose public half is RELEASE_KEY below. With --from or --archive, the script
#   checks that signature (ssh-keygen, from OpenSSH), then the archive against its digest in
#   SHA256SUMS, then every file of the release against its MANIFEST.sha256, before it installs
#   anything. --unsigned installs an archive with no signature (a local build): its files are
#   still checked against SHA256SUMS, when there is one, and the manifest.
# - --from fetches SHA256SUMS, its signature and this platform's archive from a version folder
#   (with curl or wget for a URL; copied for a path). Nothing else is downloaded.
# - Inside an unpacked release there is no signature to check: the files are checked against
#   the manifest only.
# - It installs the release to <prefix>/share/patina/<version>/ (default prefix ~/.local) and
#   links <prefix>/bin/patina to it, replacing an earlier link. The release's `patina` finds
#   its SDK and its packer beside itself.
# - --uninstall removes the link and every installed version.
set -eu

# The release key's public half (tools/release/release-key.pub; install.ps1 holds the same).
RELEASE_KEY="ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBrcXcMrs98GFVe5oflveJF6vwzMxoDRQiVfHmwD2rKF"

prefix="${HOME}/.local"
archive=""
from=""
link=1
unsigned=0
uninstall=0
usage="usage: install.sh [--from <url|folder> | --archive <file.tar.gz>] [--prefix <dir>] [--no-link] [--unsigned] [--uninstall]"
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) prefix="$2"; shift 2 ;;
    --archive) archive="$2"; shift 2 ;;
    --from) from="$2"; shift 2 ;;
    --no-link) link=0; shift ;;
    --unsigned) unsigned=1; shift ;;
    --uninstall) uninstall=1; shift ;;
    *) echo "$usage" >&2; exit 2 ;;
  esac
done
[ -z "$archive" ] || [ -z "$from" ] || { echo "install.sh: give --from or --archive, not both" >&2; exit 2; }

say() { echo "install.sh: $*"; }
die() { echo "install.sh: $*" >&2; exit 1; }

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  else die "no sha256sum or shasum to check the release with"
  fi
}

if [ "$uninstall" = 1 ]; then
  if [ -L "$prefix/bin/patina" ]; then
    case "$(readlink "$prefix/bin/patina")" in
      "$prefix/share/patina/"*) rm -f "$prefix/bin/patina"; say "removed $prefix/bin/patina" ;;
      *) say "left $prefix/bin/patina: it points elsewhere" ;;
    esac
  fi
  rm -rf "$prefix/share/patina"
  say "removed $prefix/share/patina"
  exit 0
fi

work=""
cleanup() { [ -n "$work" ] && rm -rf "$work"; return 0; }
trap cleanup EXIT INT TERM
mkdir -p "$prefix/share/patina"
work=$(mktemp -d "$prefix/share/patina/.install.XXXXXX")

# `SHA256SUMS` in folder $1, signed by the release key, or the install stops.
check_signature() {
  sums="$1/SHA256SUMS"
  [ -f "$sums.sig" ] || die "no SHA256SUMS.sig beside SHA256SUMS in $1: not installing an unsigned release (--unsigned for a local build)"
  command -v ssh-keygen >/dev/null 2>&1 || die "no ssh-keygen (OpenSSH) to check the release's signature with"
  printf 'patina-release namespaces="patina-release" %s\n' "$RELEASE_KEY" > "$work/allowed_signers"
  ssh-keygen -Y verify -f "$work/allowed_signers" -I patina-release -n patina-release \
    -s "$sums.sig" < "$sums" >/dev/null 2>&1 \
    || die "SHA256SUMS in $1 is not signed by the release key: not installing it"
  say "checked SHA256SUMS's signature (the release key)"
}

# Fetch $1/$2 into $3: a URL with curl or wget, a path by copying.
fetch() {
  case "$1" in
    http://*|https://*|file://*)
      if command -v curl >/dev/null 2>&1; then curl -fsSL -o "$3" "${1%/}/$2"
      elif command -v wget >/dev/null 2>&1; then wget -q -O "$3" "${1%/}/$2"
      else die "no curl or wget to fetch ${1%/}/$2 with"
      fi || die "couldn't fetch ${1%/}/$2" ;;
    *) cp "${1%/}/$2" "$3" 2>/dev/null || die "no $2 in $1" ;;
  esac
}

if [ -n "$from" ]; then
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target=x86_64-unknown-linux-gnu ;;
    Linux-aarch64) target=aarch64-unknown-linux-gnu ;;
    Darwin-x86_64) target=x86_64-apple-darwin ;;
    Darwin-arm64) target=aarch64-apple-darwin ;;
    *) die "no release is built for $(uname -s) $(uname -m)" ;;
  esac
  mkdir -p "$work/from"
  fetch "$from" SHA256SUMS "$work/from/SHA256SUMS"
  fetch "$from" SHA256SUMS.sig "$work/from/SHA256SUMS.sig"
  check_signature "$work/from"
  name=$(awk -v t="-$target.tar.gz" '{ f = $2; sub(/^\*/, "", f) } f ~ /^patina-/ && substr(f, length(f) - length(t) + 1) == t { print f; exit }' "$work/from/SHA256SUMS")
  [ -n "$name" ] || die "the release at $from has no archive for $target"
  fetch "$from" "$name" "$work/from/$name"
  say "fetched $name"
  archive="$work/from/$name"
  signed=1
elif [ -n "$archive" ]; then
  [ -f "$archive" ] || die "no archive at $archive"
  if [ "$unsigned" = 1 ]; then
    signed=0
  else
    check_signature "$(dirname "$archive")"
    signed=1
  fi
fi

if [ -n "$archive" ]; then
  sums="$(dirname "$archive")/SHA256SUMS"
  base="$(basename "$archive")"
  if [ -f "$sums" ]; then
    want=$(awk -v f="$base" '$2 == f || $2 == "*" f { print $1 }' "$sums")
    [ -n "$want" ] || die "$sums lists no $base"
    [ "$(sha256 "$archive")" = "$want" ] || die "$base doesn't match its digest in SHA256SUMS: not installing it"
    say "checked $base against SHA256SUMS"
  elif [ "$signed" = 1 ]; then
    die "no SHA256SUMS beside $base"
  else
    say "no SHA256SUMS beside $base: checking the files inside it only"
  fi
  mkdir -p "$work/unpack"
  tar -xzf "$archive" -C "$work/unpack"
  set -- "$work/unpack"/*/
  [ $# -eq 1 ] && [ -d "$1" ] || die "$base doesn't hold one release folder"
  src="${1%/}"
else
  src=$(cd "$(dirname "$0")" && pwd)
  say "installing the unpacked release in $src: there is no signature to check here (--from or --archive check it)"
fi

[ -f "$src/VERSION" ] && [ -x "$src/bin/patina" ] || die "$src is not an unpacked release (no VERSION or bin/patina)"
[ -f "$src/MANIFEST.sha256" ] || die "$src has no MANIFEST.sha256 to check its files by"
version=$(cat "$src/VERSION")
# Every file the manifest lists, as it lists it.
bad=0
while read -r want path; do
  [ -f "$src/$path" ] || { echo "install.sh: missing $path" >&2; bad=1; continue; }
  [ "$(sha256 "$src/$path")" = "$want" ] || { echo "install.sh: $path doesn't match the manifest" >&2; bad=1; }
done < "$src/MANIFEST.sha256"
[ "$bad" = 0 ] || die "the release's files don't match its manifest: not installing it"
say "checked $(wc -l < "$src/MANIFEST.sha256" | tr -d ' ') files of patina $version"

dest="$prefix/share/patina/$version"
rm -rf "$dest.new"
cp -R "$src" "$dest.new"
rm -rf "$dest"
mv "$dest.new" "$dest"
say "installed patina $version in $dest"

if [ "$link" = 1 ]; then
  mkdir -p "$prefix/bin"
  ln -sfn "$dest/bin/patina" "$prefix/bin/patina"
  say "linked $prefix/bin/patina"
  "$prefix/bin/patina" --version
  case ":${PATH}:" in
    *":$prefix/bin:"*) ;;
    *) say "add $prefix/bin to your PATH to run patina by name" ;;
  esac
else
  "$dest/bin/patina" --version
fi
