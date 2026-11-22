# build.ps1: the creator toolchain's archive for Windows (x86_64), built locally, as
# tools/release/build.sh builds Linux's. Nothing is uploaded or published: releasing is the
# owner's call (creator-toolchain spec, Q2).
#
#   powershell -ExecutionPolicy Bypass -File tools\release\build.ps1 [-Engine <checkout>] [-Out <dir>] [-Version <v>]
#
# It builds patina.exe (profile `dist`) from this checkout and the engine's packer,
# cargo-mod.exe (the engine's `release` profile), from the engine checkout (default: the
# `engine` link or junction). It copies the host bundle of the engine's SDK into
# sdk\<track>\ with SDK.toml, adds install.ps1, the README, VERSION and MANIFEST.sha256,
# packs patina-<version>-<target>.zip into <Out> (default target\release-archives) and
# writes its digest into <Out>\SHA256SUMS. The engine builds in its own target folder
# (ENGINE_TARGET_DIR, default <engine>\target; with CARGO_TARGET_DIR set, that plus
# "-engine"): one target folder per tree.
param(
    [string]$Engine = '',
    [string]$Out = '',
    [string]$Version = $env:PATINA_RELEASE_VERSION
)
$ErrorActionPreference = 'Stop'
function Run([string]$what, [scriptblock]$block) {
    & $block
    if ($LASTEXITCODE -ne 0) { Write-Error "build.ps1: $what failed ($LASTEXITCODE)"; exit 1 }
}

$here = $PSScriptRoot
$root = (Resolve-Path (Join-Path $here '..\..')).Path
if ($Engine -eq '') { $Engine = Join-Path $root 'engine' }
$Engine = (Get-Item $Engine).FullName
if ((Get-Item $Engine).LinkType -eq 'Junction') { $Engine = (Get-Item $Engine).Target | Select-Object -First 1 }
if (-not (Test-Path (Join-Path $Engine 'crates\manifold-wasm-abi\wit\host.json'))) { Write-Error "build.ps1: no engine checkout at $Engine"; exit 2 }
if ($Out -eq '') { $Out = Join-Path $root 'target\release-archives' }

# The commits: given (PATINA_BUILD_COMMIT, PATINA_ENGINE_COMMIT), else asked of git.
$commit = $env:PATINA_BUILD_COMMIT
if ([string]::IsNullOrEmpty($commit)) {
    $commit = (git -C $root rev-parse --short=10 HEAD).Trim()
    if ((git -C $root status --porcelain --untracked-files=no) -ne $null) { $commit = "$commit-dirty" }
}
$engineCommit = $env:PATINA_ENGINE_COMMIT
if ([string]::IsNullOrEmpty($engineCommit)) {
    $engineCommit = (git -C $Engine rev-parse --short=10 HEAD).Trim()
    if ((git -C $Engine status --porcelain --untracked-files=no) -ne $null) { $engineCommit = "$engineCommit-dirty" }
}
if ([string]::IsNullOrEmpty($Version)) { $Version = "0.0.0-local." + ($commit -replace '-dirty$', '') }
$target = ((rustc -vV | Select-String '^host: ') -replace '^host: ', '').Trim()
$contract = (Get-Content (Join-Path $Engine 'crates\manifold-wasm-abi\wit\CONTRACT_VERSION') -TotalCount 1).Trim()
$track = ($contract.Split('.')[0..1]) -join '.'
$name = "patina-$Version-$target"
Write-Host "build.ps1: $name (SDK $track, contract $contract, engine $engineCommit)"

$patinaTarget = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$env:PATINA_RELEASE_VERSION = $Version
$env:PATINA_BUILD_COMMIT = $commit
Push-Location $root
Run 'building patina' { cargo build --locked --profile dist -p patina }
Pop-Location
$engineTarget = if ($env:ENGINE_TARGET_DIR) { $env:ENGINE_TARGET_DIR } elseif ($env:CARGO_TARGET_DIR) { "$($env:CARGO_TARGET_DIR)-engine" } else { Join-Path $Engine 'target' }
$saved = $env:CARGO_TARGET_DIR
$env:CARGO_TARGET_DIR = $engineTarget
Push-Location $Engine
Run 'building cargo-mod' { cargo build --locked --release -p cargo-mod }
Pop-Location
$env:CARGO_TARGET_DIR = $saved

$stage = Join-Path $Out "stage\$name"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
$sdk = Join-Path $stage "sdk\$track"
New-Item -ItemType Directory -Force (Join-Path $stage 'bin'), (Join-Path $sdk 'crates\manifold-wasm-abi'), (Join-Path $sdk 'crates\manifold-contract'), (Join-Path $sdk 'docs\engine-content') | Out-Null
Copy-Item (Join-Path $patinaTarget 'dist\patina.exe') (Join-Path $stage 'bin\patina.exe')
Copy-Item (Join-Path $engineTarget 'release\cargo-mod.exe') (Join-Path $stage 'bin\cargo-mod.exe')
Copy-Item -Recurse (Join-Path $Engine 'crates\manifold-wasm-abi\wit') (Join-Path $sdk 'crates\manifold-wasm-abi\wit')
Copy-Item (Join-Path $Engine 'crates\manifold-contract\signatures.txt') (Join-Path $sdk 'crates\manifold-contract\')
Copy-Item (Join-Path $Engine 'docs\engine-content\*.ron') (Join-Path $sdk 'docs\engine-content\')
$utf8 = New-Object System.Text.UTF8Encoding $false
[IO.File]::WriteAllText((Join-Path $sdk 'SDK.toml'), "# The host bundle of SDK $track, copied by tools\release\build.ps1 from an engine checkout.`ntrack = `"$track`"`ncontract = `"$contract`"`nengine = `"$engineCommit`"`n", $utf8)
Copy-Item (Join-Path $here 'install.ps1') (Join-Path $stage 'install.ps1')
$readme = (Get-Content -Raw (Join-Path $here 'README.txt')) -replace '@VERSION@', $Version -replace '@TARGET@', $target -replace '@TRACK@', $track -replace '@ENGINE@', $engineCommit -replace '@COMMIT@', $commit
[IO.File]::WriteAllText((Join-Path $stage 'README.txt'), $readme, $utf8)
[IO.File]::WriteAllText((Join-Path $stage 'VERSION'), "$Version`n", $utf8)

# What the archive holds, checked: the packer packs for the SDK the bundle is.
Run 'patina --version' { & (Join-Path $stage 'bin\patina.exe') --version }
$packs = (& (Join-Path $stage 'bin\cargo-mod.exe') mod --version) -join ' '
Write-Host $packs
if ($packs -notmatch "\(SDK $([regex]::Escape($track))[,)]") { Write-Error "build.ps1: the packer ($packs) doesn't pack for SDK $track"; exit 1 }

$lines = Get-ChildItem -Recurse -File $stage | Where-Object { $_.Name -ne 'MANIFEST.sha256' } | ForEach-Object {
    $rel = $_.FullName.Substring($stage.Length + 1) -replace '\\', '/'
    "{0}  {1}" -f (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLower(), $rel
} | Sort-Object { $_.Substring(66) }
[IO.File]::WriteAllText((Join-Path $stage 'MANIFEST.sha256'), (($lines -join "`n") + "`n"), $utf8)
$archive = Join-Path $Out "$name.zip"
if (Test-Path $archive) { Remove-Item -Force $archive }
Compress-Archive -Path $stage -DestinationPath $archive
$hash = (Get-FileHash -Algorithm SHA256 $archive).Hash.ToLower()
[IO.File]::WriteAllText("$archive.sha256", "$hash  $name.zip`n", $utf8)
$all = Get-ChildItem (Join-Path $Out '*.sha256') | ForEach-Object { (Get-Content $_ -TotalCount 1) } | Sort-Object { ($_ -split '\s+', 2)[1] }
[IO.File]::WriteAllText((Join-Path $Out 'SHA256SUMS'), (($all -join "`n") + "`n"), $utf8)
Write-Host ("build.ps1: $archive ({0:N1} MB)" -f ((Get-Item $archive).Length / 1MB))
