#!/bin/sh
# install.sh: install the Patina creator toolchain (Linux; macOS once a release is built
# for it) from a release archive. Nothing is downloaded: give the archive, or run the
# script inside an unpacked release.
#
#   ./install.sh [--prefix <dir>] [--archive <patina-…​.tar.gz>] [--no-link] [--uninstall]
#
# - It checks the archive against the SHA256SUMS beside it (when there is one), and every
#   file of the release against its MANIFEST.sha256, before it installs anything.
# - It installs the release to <prefix>/share/patina/<version>/ (default prefix ~/.local)
#   and links <prefix>/bin/patina to it, replacing an earlier link. The release's
#   `patina` finds its SDK and its packer beside itself.
# - --uninstall removes the link and every installed version.
set -eu

prefix="${HOME}/.local"
archive=""
link=1
uninstall=0
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) prefix="$2"; shift 2 ;;
    --archive) archive="$2"; shift 2 ;;
    --no-link) link=0; shift ;;
    --uninstall) uninstall=1; shift ;;
    *) echo "usage: install.sh [--prefix <dir>] [--archive <file.tar.gz>] [--no-link] [--uninstall]" >&2; exit 2 ;;
  esac
done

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

unpacked=""
cleanup() { [ -n "$unpacked" ] && rm -rf "$unpacked"; return 0; }
trap cleanup EXIT INT TERM

if [ -n "$archive" ]; then
  [ -f "$archive" ] || die "no archive at $archive"
  sums="$(dirname "$archive")/SHA256SUMS"
  base="$(basename "$archive")"
  if [ -f "$sums" ]; then
    want=$(awk -v f="$base" '$2 == f || $2 == "*" f { print $1 }' "$sums")
    [ -n "$want" ] || die "$sums lists no $base"
    [ "$(sha256 "$archive")" = "$want" ] || die "$base doesn't match its digest in $sums: not installing it"
    say "checked $base against SHA256SUMS"
  else
    say "no SHA256SUMS beside $base: checking the files inside it only"
  fi
  mkdir -p "$prefix/share/patina"
  unpacked=$(mktemp -d "$prefix/share/patina/.unpack.XXXXXX")
  tar -xzf "$archive" -C "$unpacked"
  set -- "$unpacked"/*/
  [ $# -eq 1 ] && [ -d "$1" ] || die "$base doesn't hold one release folder"
  src="${1%/}"
else
  src=$(cd "$(dirname "$0")" && pwd)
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
mkdir -p "$prefix/share/patina"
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
