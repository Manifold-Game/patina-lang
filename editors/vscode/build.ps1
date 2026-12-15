# Build the Patina extension for VS Code into a folder: installs the locked
# dependencies, packages the extension, and prints the .vsix's path.
#
# Usage: editors/vscode/build.ps1 <output folder>
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$OutDir
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$out = (Resolve-Path -LiteralPath $OutDir).Path
$version = (Get-Content -Raw -LiteralPath (Join-Path $here 'package.json') | ConvertFrom-Json).version
$vsix = Join-Path $out "patina-$version.vsix"
# npm writes its warnings to stderr, which Windows PowerShell would take for errors:
# the exit codes say whether it worked.
$ErrorActionPreference = 'Continue'
Push-Location $here
try {
    # Their progress goes to the console; only the .vsix's path is this script's output.
    npm ci --no-audit --no-fund | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "npm ci failed ($LASTEXITCODE)" }
    npx --no-install vsce package --out $vsix | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "vsce package failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}
Write-Output $vsix
