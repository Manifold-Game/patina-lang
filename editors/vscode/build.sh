#!/usr/bin/env sh
# Build the Patina extension for VS Code into a folder: installs the locked
# dependencies, packages the extension, and prints the .vsix's path.
#
# Usage: editors/vscode/build.sh <output folder>
set -eu
if [ "$#" -ne 1 ]; then
    echo "usage: $0 <output folder>" >&2
    exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"
out=$(cd "$1" && pwd)
cd "$here"
version=$(node -p "require('./package.json').version")
vsix="$out/patina-$version.vsix"
npm ci --no-audit --no-fund >&2
npx --no-install vsce package --out "$vsix" >&2
echo "$vsix"
