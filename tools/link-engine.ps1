# Link an engine checkout at engine/ in this repository, for the tests that read
# Manifold's host bundle and for the engine end-to-end tests (e2e/manifold).
#
#   tools/link-engine.ps1 <path to a Manifold checkout or worktree>
#
# engine/ is ignored by git. Tests that need it skip when it is missing.
param([Parameter(Mandatory = $true)][string]$Engine)
$root = Split-Path -Parent $PSScriptRoot
$link = Join-Path $root "engine"
if (Test-Path $link) { (Get-Item $link).Delete() }
New-Item -ItemType Junction -Path $link -Target (Resolve-Path $Engine) | Out-Null
Write-Output "engine/ -> $(Resolve-Path $Engine)"
