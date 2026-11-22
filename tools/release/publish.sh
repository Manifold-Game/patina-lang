#!/usr/bin/env bash
# tools/release/publish.sh: upload one staged release (stage-site.sh) to the docs site's
# host, where docs.manifold.quest/patina/<version>/ serves it.
#
#   tools/release/publish.sh [--site <dir>] --version <v> [--dry-run | --apply]
#
# NOT RUN YET. Publishing waits on the owner (the name, Q8). Dry run by default: it checks
# the staged folder (signature and digests) and prints every remote command and every file
# it would write. It never connects to the host. --apply also needs
# PATINA_PUBLISH_APPROVED=<v> in the environment, set by the owner for that one release.
#
# On the host (DOCS_HOST, default hetzner):
#   /srv/patina-releases/<v>/        the release, uploaded to <v>.partial and renamed: a
#                                    version is never replaced (the run stops if it exists)
#   /srv/patina-releases/latest.txt  <v>, written last, so `latest` never names a partial release
# Caddy serves /srv/patina-releases at docs.manifold.quest/patina/ once the docs site's
# Caddy file has the route in hosting/manifold-docs.patina.caddy (the engine's
# deploy/docs/manifold-docs.caddy; a docs deploy installs it). This script touches neither
# Caddy nor the docs site.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
HOST="${DOCS_HOST:-hetzner}"
BASE=/srv/patina-releases
site="$root/target/release-site"
version=""
apply=0
usage="usage: tools/release/publish.sh [--site <dir>] --version <v> [--dry-run | --apply]"
while [ $# -gt 0 ]; do
  case "$1" in
    --site) site="$2"; shift 2 ;;
    --version) version="$2"; shift 2 ;;
    --apply) apply=1; shift ;;
    --dry-run) shift ;;
    *) echo "$usage" >&2; exit 2 ;;
  esac
done
[ -n "$version" ] || { echo "$usage" >&2; exit 2; }
dir="$site/patina/$version"
[ -d "$dir" ] || { echo "publish.sh: nothing staged at $dir (tools/release/stage-site.sh)" >&2; exit 1; }
[ "$(cat "$site/patina/latest.txt" 2>/dev/null)" = "$version" ] \
  || { echo "publish.sh: $site/patina/latest.txt doesn't name $version" >&2; exit 1; }
# The staged files are the signed ones, and nothing else is in the folder.
"$here/verify.sh" "$dir"
extra=$(cd "$dir" && find . -type f ! -name SHA256SUMS ! -name SHA256SUMS.sig | sed 's|^\./||' | LC_ALL=C sort \
  | comm -23 - <(awk '{ sub(/^\*/, "", $2); print $2 }' "$dir/SHA256SUMS" | LC_ALL=C sort))
[ -z "$extra" ] || { echo "publish.sh: $dir holds files SHA256SUMS doesn't list: $extra" >&2; exit 1; }

prepare=(ssh "$HOST" "if [ ! -d $BASE ]; then sudo install -d -m 755 -o \$(id -un) -g \$(id -gn) $BASE; fi; \
if [ -e $BASE/$version ]; then echo 'publish.sh: $BASE/$version exists; a version is never replaced' >&2; exit 1; fi; \
rm -rf $BASE/$version.partial")
upload=(rsync -a --chmod=D755,F644 "$dir/" "$HOST:$BASE/$version.partial/")
finish=(ssh "$HOST" "mv -T $BASE/$version.partial $BASE/$version && printf '%s\n' $version > $BASE/latest.txt.new && mv -f $BASE/latest.txt.new $BASE/latest.txt")
check=(curl -fsS -o /dev/null "https://docs.manifold.quest/patina/$version/SHA256SUMS")

if [ $apply = 0 ]; then
  echo
  echo "Dry run: nothing was sent to $HOST. Plan for patina $version:"
  echo
  echo "Remote commands:"
  echo "  ${prepare[*]}"
  echo "  ${upload[*]}"
  echo "  ${finish[*]}"
  echo "  ${check[*]}   (Caddy must already route /patina/: hosting/manifold-docs.patina.caddy)"
  echo
  echo "Files it would write on $HOST:"
  (cd "$dir" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | sed "s|^|  $BASE/$version/|")
  echo "  $BASE/latest.txt ($version, last)"
  echo
  echo "Nothing else on $HOST is read or changed. --apply with PATINA_PUBLISH_APPROVED=$version publishes."
  exit 0
fi

[ "${PATINA_PUBLISH_APPROVED:-}" = "$version" ] \
  || { echo "publish.sh: --apply needs PATINA_PUBLISH_APPROVED=$version (the owner's approval of this release)" >&2; exit 1; }
"${prepare[@]}"
"${upload[@]}"
"${finish[@]}"
if "${check[@]}"; then
  echo "publish.sh: https://docs.manifold.quest/patina/$version/ serves patina $version"
else
  echo "publish.sh: uploaded, but https://docs.manifold.quest/patina/$version/ doesn't answer: is the Caddy route installed?" >&2
  exit 1
fi
