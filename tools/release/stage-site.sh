#!/usr/bin/env bash
# tools/release/stage-site.sh: lay out one release as docs.manifold.quest/patina/<version>/
# serves it, in a local folder, and sign it. Nothing is uploaded: publish.sh would do that.
#
#   tools/release/stage-site.sh --version <v> [--out <site>] <archive>...
#
# <archive> is each platform's archive from build.sh / build.ps1
# (patina-<v>-<target>.tar.gz or .zip); when a SHA256SUMS sits beside one, the archive is
# checked against it first (a copy brought from another machine). It writes:
#
#   <site>/patina/<v>/                 one release, never changed once published
#     patina-<v>-<target>.tar.gz|.zip  the archives
#     install.sh, install.ps1          the install scripts (the release key baked in)
#     release-key.pub                  the release key's public half
#     index.html                       what the folder holds and how to install from it
#     SHA256SUMS                       every file above
#     SHA256SUMS.sig                   SHA256SUMS signed by the release key (sign.sh)
#   <site>/patina/latest.txt           <v>: publish.sh uploads it last
#
# <site> defaults to target/release-site.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
out="$root/target/release-site"
version=""
archives=()
while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    -*) echo "usage: tools/release/stage-site.sh --version <v> [--out <site>] <archive>..." >&2; exit 2 ;;
    *) archives+=("$1"); shift ;;
  esac
done
[ -n "$version" ] && [ ${#archives[@]} -gt 0 ] \
  || { echo "usage: tools/release/stage-site.sh --version <v> [--out <site>] <archive>..." >&2; exit 2; }
case "$version" in
  *[!0-9A-Za-z.+-]*|.*) echo "stage-site.sh: $version is not a version" >&2; exit 2 ;;
esac

dir="$out/patina/$version"
rm -rf "$dir"
mkdir -p "$dir"
rows=""
for a in "${archives[@]}"; do
  name=$(basename "$a")
  case "$name" in
    "patina-$version-"*.tar.gz|"patina-$version-"*.zip) ;;
    *) echo "stage-site.sh: $name is not an archive of patina $version" >&2; exit 1 ;;
  esac
  sums="$(dirname "$a")/SHA256SUMS"
  if [ -f "$sums" ]; then
    want=$(awk -v f="$name" '$2 == f || $2 == "*" f { print $1 }' "$sums")
    [ -n "$want" ] || { echo "stage-site.sh: $sums lists no $name" >&2; exit 1; }
    [ "$(sha256sum "$a" | cut -d' ' -f1)" = "$want" ] || { echo "stage-site.sh: $name doesn't match $sums" >&2; exit 1; }
  fi
  cp "$a" "$dir/$name"
  target=${name#"patina-$version-"}; target=${target%.tar.gz}; target=${target%.zip}
  rows="$rows      <tr><td><a href=\"$name\">$name</a></td><td>$target</td><td>$(du -h "$a" | cut -f1)</td></tr>
"
done
cp "$here/install.sh" "$here/install.ps1" "$here/release-key.pub" "$dir/"
chmod 644 "$dir"/*
chmod 755 "$dir/install.sh"

url="https://docs.manifold.quest/patina/$version/"
cat > "$dir/index.html" <<HTML
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Patina $version</title>
  <style>
    body { font: 16px/1.5 system-ui, sans-serif; max-width: 48rem; margin: 2rem auto; padding: 0 1rem; }
    code, pre { font-family: ui-monospace, monospace; }
    pre { background: #f3f3f3; padding: .75rem; overflow-x: auto; }
    td, th { padding: .25rem .75rem .25rem 0; text-align: left; }
  </style>
</head>
<body>
  <h1>Patina $version</h1>
  <p>The creator toolchain for Manifold mods: the compiler, formatter, language server and packer.</p>
  <h2>Install</h2>
  <p>Linux:</p>
  <pre>curl -fsSLO ${url}install.sh
sh install.sh --from $url</pre>
  <p>Windows (PowerShell):</p>
  <pre>Invoke-WebRequest -UseBasicParsing ${url}install.ps1 -OutFile install.ps1
powershell -ExecutionPolicy Bypass -File install.ps1 -From $url</pre>
  <p>The install scripts check that <code>SHA256SUMS</code> is signed by the release key
  (<a href="release-key.pub">release-key.pub</a>, also written into each script), then the archive
  and every file in it, before they install anything.</p>
  <h2>Files</h2>
  <table>
    <thead><tr><th>Archive</th><th>Platform</th><th>Size</th></tr></thead>
    <tbody>
$rows    </tbody>
  </table>
  <p><a href="SHA256SUMS">SHA256SUMS</a> · <a href="SHA256SUMS.sig">SHA256SUMS.sig</a> ·
  <a href="install.sh">install.sh</a> · <a href="install.ps1">install.ps1</a></p>
</body>
</html>
HTML
chmod 644 "$dir/index.html"

(cd "$dir" && find . -maxdepth 1 -type f ! -name 'SHA256SUMS*' | sed 's|^\./||' | LC_ALL=C sort \
  | xargs sha256sum > SHA256SUMS)
"$here/sign.sh" "$dir"
chmod 644 "$dir/SHA256SUMS" "$dir/SHA256SUMS.sig"
echo "$version" > "$out/patina/latest.txt"
echo "stage-site.sh: $dir ($(find "$dir" -type f | wc -l) files), latest.txt = $version"
